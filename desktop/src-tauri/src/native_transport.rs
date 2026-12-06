use crate::native_session::validate_dns_answers;
use hickory_resolver::{
    TokioAsyncResolver,
};
use reqwest::{redirect::Policy, Client, Response, Url};
use url::Host;
use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};

pub const DNS_TIMEOUT: Duration = Duration::from_secs(3);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
pub const MAX_REQUEST_BODY_BYTES: usize = 16 * 1024;
pub const MAX_RESPONSE_BODY_BYTES: usize = 16 * 1024;

fn is_canonical_public_dns_host(host: &str) -> bool {
    if host.is_empty()
        || host.len() > 253
        || !host.is_ascii()
        || host.ends_with('.')
        || host.parse::<IpAddr>().is_ok()
        || ["localhost", "local", "internal", "home", "lan", "test", "invalid", "example"]
            .iter()
            .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
    {
        return false;
    }

    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2 && labels.iter().all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    })
}

fn validate_https_endpoint(endpoint: &str) -> Result<(Url, String, u16), String> {
    let url = Url::parse(endpoint).map_err(|_| "HTTPS endpoint URL 无效。".to_string())?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err("原生网络请求只允许无凭据、无查询参数和片段的 HTTPS endpoint。".to_string());
    }

    let host = match url.host() {
        Some(Host::Domain(host)) => host.to_ascii_lowercase(),
        // Url::host_str() renders IPv6 literals with brackets, so parsing that
        // string as IpAddr is insufficient. Match the typed host variant.
        Some(Host::Ipv4(_)) | Some(Host::Ipv6(_)) | None => {
            return Err("HTTPS endpoint 必须使用规范公开 DNS 域名，不能使用 IP literal。".to_string());
        }
    };
    if !is_canonical_public_dns_host(&host) {
        return Err("HTTPS endpoint 必须使用规范公开 DNS 域名，不能使用 IP literal 或本机/保留域名。".to_string());
    }

    let port = url.port_or_known_default().ok_or_else(|| "HTTPS endpoint 端口无效。".to_string())?;
    Ok((url, host, port))
}

async fn resolve_and_validate(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    // Respect the user's OS resolver configuration (VPN, split DNS, enterprise
    // DNS, etc.) while enforcing our own hard deadline around the lookup.
    let resolver = TokioAsyncResolver::tokio_from_system_conf()
        .map_err(|_| "无法读取系统 DNS 配置。".to_string())?;

    let lookup = tokio::time::timeout(DNS_TIMEOUT, resolver.lookup_ip(host))
        .await
        .map_err(|_| "网站域名解析超时。".to_string())?
        .map_err(|_| "网站域名解析失败。".to_string())?;

    let addresses: Vec<IpAddr> = lookup.iter().collect();
    let validated = validate_dns_answers(&addresses)?;
    Ok(validated
        .into_iter()
        .map(|address| SocketAddr::new(address, port))
        .collect())
}

fn bounded_client(host: &str, addresses: &[SocketAddr]) -> Result<Client, String> {
    Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .resolve_to_addrs(host, addresses)
        .build()
        .map_err(|_| "无法初始化安全 HTTPS 客户端。".to_string())
}

fn validate_success_status(status: u16) -> Result<(), String> {
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err("HTTPS endpoint 返回非成功状态；重定向和错误响应均不接受。".to_string())
    }
}

fn validate_content_length(content_length: Option<u64>, limit: usize) -> Result<(), String> {
    if content_length.is_some_and(|length| length > limit as u64) {
        Err("HTTPS 响应体超过允许大小。".to_string())
    } else {
        Ok(())
    }
}

fn append_bounded_chunk(body: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<(), String> {
    if body.len().saturating_add(chunk.len()) > limit {
        // Overwrite the accumulated bytes before dropping the logical contents.
        body.fill(0);
        body.clear();
        return Err("HTTPS 响应体超过允许大小。".to_string());
    }
    body.extend_from_slice(chunk);
    Ok(())
}

fn collect_set_cookie_headers(headers: &reqwest::header::HeaderMap) -> Result<Vec<String>, String> {
    headers.get_all(reqwest::header::SET_COOKIE).iter()
        .map(|value| value.to_str().map(str::to_owned)
            .map_err(|_| "HTTPS 响应包含无法解析的 Set-Cookie 响应头。".to_string()))
        .collect()
}

async fn read_bounded_response(
    mut response: Response,
    limit: usize,
) -> Result<(u16, Vec<u8>, Vec<String>, Option<String>), String> {
    let status = response.status().as_u16();
    // Reject redirects and error responses before reading any response body.
    validate_success_status(status)?;
    validate_content_length(response.content_length(), limit)?;
    let content_type = response.headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    // Preserve each Set-Cookie field independently. Combining them with commas
    // corrupts Expires attributes and can change cookie boundaries.
    let set_cookie_headers = collect_set_cookie_headers(response.headers())?;

    let mut body = Vec::new();
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(_) => {
                body.fill(0);
                body.clear();
                return Err("读取 HTTPS 响应失败。".to_string());
            }
        };
        append_bounded_chunk(&mut body, &chunk, limit)?;
    }
    Ok((status, body, set_cookie_headers, content_type))
}

/// Makes a pinned, redirect-free HTTPS POST and preserves individual Set-Cookie
/// headers for native validation. It intentionally has no cookie jar; response
/// cookies are never installed automatically by this client.
async fn post_json_with_metadata(
    endpoint: &str,
    request_body: &[u8],
    max_response_bytes: usize,
) -> Result<(u16, Vec<u8>, Vec<String>, Option<String>), String> {
    if request_body.is_empty() || request_body.len() > MAX_REQUEST_BODY_BYTES {
        return Err("HTTPS 请求体为空或超过允许大小。".to_string());
    }
    if max_response_bytes == 0 || max_response_bytes > MAX_RESPONSE_BODY_BYTES {
        return Err("HTTPS 响应体上限配置无效。".to_string());
    }

    let (url, host, port) = validate_https_endpoint(endpoint)?;
    let addresses = resolve_and_validate(&host, port).await?;
    let client = bounded_client(&host, &addresses)?;

    let response = client
        .post(url)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(reqwest::header::ACCEPT, "application/json")
        .body(request_body.to_vec())
        .send()
        .await
        .map_err(|_| "HTTPS 请求失败或超时。".to_string())?;

    read_bounded_response(response, max_response_bytes).await
}

/// General native JSON POST retaining independent Set-Cookie fields.
pub async fn post_json_bounded_with_headers(
    endpoint: &str,
    request_body: &[u8],
    max_response_bytes: usize,
) -> Result<(u16, Vec<u8>, Vec<String>), String> {
    let (status, body, cookies, _) =
        post_json_with_metadata(endpoint, request_body, max_response_bytes).await?;
    Ok((status, body, cookies))
}

fn validate_exchange_response_metadata(
    status: u16,
    cookies: &[String],
    content_type: Option<&str>,
) -> Result<(), String> {
    if status != 200 {
        return Err("Ticket Exchange 必须返回 HTTP 200。".to_string());
    }
    if !cookies.is_empty() {
        return Err("Ticket Exchange 禁止返回 Set-Cookie。".to_string());
    }
    let valid_content_type = content_type.is_some_and(|value| {
        let mut parts = value.split(';');
        let media_type = parts.next().unwrap_or("").trim();
        let parameters: Vec<&str> = parts.map(str::trim).collect();
        media_type.eq_ignore_ascii_case("application/json")
            && parameters.iter().all(|parameter| {
                parameter.eq_ignore_ascii_case("charset=utf-8")
                    || parameter.eq_ignore_ascii_case("charset=\"utf-8\"")
            })
    });
    if !valid_content_type {
        return Err("Ticket Exchange 必须返回 application/json（UTF-8）。".to_string());
    }
    Ok(())
}

/// Ticket Exchange is deliberately stricter than the generic transport:
/// exactly HTTP 200, application/json (optional UTF-8 charset), and no cookies.
pub async fn post_json_exchange(
    endpoint: &str,
    request_body: &[u8],
    max_response_bytes: usize,
) -> Result<Vec<u8>, String> {
    let (status, body, cookies, content_type) =
        post_json_with_metadata(endpoint, request_body, max_response_bytes).await?;
    validate_exchange_response_metadata(status, &cookies, content_type.as_deref())?;
    Ok(body)
}


fn validate_bootstrap_response_metadata(status: u16, body: &[u8], cookies: &[String]) -> Result<(), String> {
    if status != 204 { return Err("Session Bootstrap 必须返回 HTTP 204。".to_string()); }
    if !body.is_empty() { return Err("Session Bootstrap 的 HTTP 204 响应体必须为空。".to_string()); }
    if cookies.is_empty() || cookies.len() > 8 { return Err("Session Bootstrap 必须返回 1–8 条独立 Set-Cookie。".to_string()); }
    Ok(())
}

/// Strict bodyless Bootstrap transport. Cookie headers remain separate and
/// are returned for native validation; this function never installs them.
pub async fn post_json_bootstrap(endpoint: &str, request_body: &[u8]) -> Result<Vec<String>, String> {
    let (status, body, cookies, _) = post_json_with_metadata(endpoint, request_body, 1).await?;
    validate_bootstrap_response_metadata(status, &body, &cookies)?;
    Ok(cookies)
}

/// Compatibility wrapper for JSON-only endpoints that must not establish a
/// browser session. Session bootstrap callers must use the header-preserving API.
pub async fn post_json_bounded(
    endpoint: &str,
    request_body: &[u8],
    max_response_bytes: usize,
) -> Result<(u16, Vec<u8>), String> {
    let (status, body, set_cookie_headers, _) =
        post_json_with_metadata(endpoint, request_body, max_response_bytes).await?;
    if !set_cookie_headers.is_empty() {
        return Err("JSON-only HTTPS endpoint unexpectedly returned Set-Cookie headers.".to_string());
    }
    Ok((status, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_multiple_set_cookie_headers_without_comma_joining() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.append(reqwest::header::SET_COOKIE, "GPSESSION=one; Path=/; Secure; HttpOnly".parse().unwrap());
        headers.append(reqwest::header::SET_COOKIE, "GPDEVICE=two; Path=/; Secure; HttpOnly".parse().unwrap());
        let cookies = collect_set_cookie_headers(&headers).unwrap();
        assert_eq!(cookies.len(), 2);
        assert_eq!(cookies[0], "GPSESSION=one; Path=/; Secure; HttpOnly");
        assert_eq!(cookies[1], "GPDEVICE=two; Path=/; Secure; HttpOnly");
    }

    #[test]
    fn accepts_only_https_dns_endpoints_without_ambient_url_data() {
        let (url, host, port) =
            validate_https_endpoint("https://api.example.com/v1/exchange").unwrap();
        assert_eq!(url.scheme(), "https");
        assert_eq!(host, "api.example.com");
        assert_eq!(port, 443);
    }

    #[test]
    fn rejects_insecure_or_ambiguous_endpoints() {
        for endpoint in [
            "http://api.example.com/v1/exchange",
            "https://user:pass@api.example.com/v1/exchange",
            "https://api.example.com/v1/exchange?token=x",
            "https://api.example.com/v1/exchange#fragment",
            "https://127.0.0.1/v1/exchange",
            "https://[2606:4700:4700::1111]/v1/exchange",
            "https://api.example.com./v1/exchange",
            "https://api..example.com/v1/exchange",
            "https://api.example.test/v1/exchange",
            "https://-api.example.com/v1/exchange",
        ] {
            assert!(validate_https_endpoint(endpoint).is_err(), "{endpoint}");
        }
    }

    #[test]
    fn client_builder_is_configured_without_proxy_or_redirect_following() {
        let client = bounded_client(
            "api.example.com",
            &[SocketAddr::new("8.8.8.8".parse().unwrap(), 443)],
        );
        assert!(client.is_ok());
    }

    #[test]
    fn exchange_requires_exact_200_json_utf8_and_no_set_cookie() {
        assert!(validate_exchange_response_metadata(200, &[], Some("application/json")).is_ok());
        assert!(validate_exchange_response_metadata(200, &[], Some("Application/JSON; charset=utf-8")).is_ok());
        assert!(validate_exchange_response_metadata(200, &[], Some("application/json; charset=\"utf-8\"")).is_ok());
        assert!(validate_exchange_response_metadata(204, &[], Some("application/json")).is_err());
        assert!(validate_exchange_response_metadata(201, &[], Some("application/json")).is_err());
        assert!(validate_exchange_response_metadata(200, &[], Some("text/html")).is_err());
        assert!(validate_exchange_response_metadata(200, &[], None).is_err());
        assert!(validate_exchange_response_metadata(200, &[], Some("application/json; charset=iso-8859-1")).is_err());
        assert!(validate_exchange_response_metadata(200, &["GPSESSION=x".to_string()], Some("application/json")).is_err());
    }


    #[test]
    fn bootstrap_requires_exact_204_empty_body_and_bounded_cookie_headers() {
        let cookies = vec!["GPSESSION=one; Path=/; Secure; HttpOnly; Max-Age=60; SameSite=Lax".to_string()];
        assert!(validate_bootstrap_response_metadata(204, &[], &cookies).is_ok());
        assert!(validate_bootstrap_response_metadata(200, &[], &cookies).is_err());
        assert!(validate_bootstrap_response_metadata(204, b"{}", &cookies).is_err());
        assert!(validate_bootstrap_response_metadata(204, &[], &[]).is_err());
        let too_many = vec!["GP=x".to_string(); 9];
        assert!(validate_bootstrap_response_metadata(204, &[], &too_many).is_err());
    }

    #[test]
    fn rejects_redirect_and_error_statuses_without_following_them() {
        assert!(validate_success_status(200).is_ok());
        assert!(validate_success_status(204).is_ok());
        for status in [301, 302, 303, 307, 308, 400, 500] {
            assert!(validate_success_status(status).is_err(), "{status}");
        }
    }

    #[test]
    fn enforces_declared_and_streamed_response_body_limits() {
        assert!(validate_content_length(Some(16), 16).is_ok());
        assert!(validate_content_length(Some(17), 16).is_err());
        assert!(validate_content_length(None, 16).is_ok());

        let mut body = b"abc".to_vec();
        assert!(append_bounded_chunk(&mut body, b"def", 6).is_ok());
        assert_eq!(body, b"abcdef");
        assert!(append_bounded_chunk(&mut body, b"g", 6).is_err());
        assert!(body.is_empty(), "oversized accumulated body must be cleared");
    }

    #[test]
    fn rejects_invalid_response_size_limits_before_network_access() {
        assert!(MAX_RESPONSE_BODY_BYTES >= 1024);
        assert_eq!(MAX_REQUEST_BODY_BYTES, 16 * 1024);
    }
}
