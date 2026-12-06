use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_EXCHANGE_RESPONSE_BYTES: usize = 16 * 1024;
pub const MAX_BOOTSTRAP_RESPONSE_BYTES: usize = 8 * 1024;
pub const MAX_SET_COOKIE_HEADERS: usize = 8;
pub const MAX_SET_COOKIE_HEADER_BYTES: usize = 4096;
pub const MAX_CHALLENGE_TTL_SECONDS: u64 = 120;
pub const MAX_SESSION_COOKIE_AGE_SECONDS: u64 = 30 * 24 * 60 * 60;

/// Closed v1 wire request. Construct only from a Rust-owned integration and
/// a consumed native pending transaction; never from frontend-supplied fields.
#[derive(Debug, Serialize)]
pub struct ExchangeRequest<'a> {
    pub protocol_version: u8,
    pub integration_id: &'a str,
    pub origin: &'a str,
    pub state: &'a str,
    pub ticket: &'a str,
}

/// Closed v1 bootstrap request. The challenge must remain in native memory.
#[derive(Debug, Serialize)]
pub struct BootstrapRequest<'a> {
    pub protocol_version: u8,
    pub challenge: &'a str,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExchangeResponse {
    pub protocol_version: u8,
    pub audience: String,
    pub origin: String,
    pub state: String,
    pub expires_at: u64,
    pub challenge: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedSessionCookie {
    /// Exact DNS host from the pinned website origin; never a parent domain.
    pub host: String,
    /// v1 only accepts host-only cookies; adapters must preserve this scope.
    pub host_only: bool,
    pub name: String,
    pub value: String,
    pub path: String,
    pub max_age_seconds: u64,
    pub same_site: SameSite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameSite {
    Lax,
    Strict,
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.as_bytes()
        .iter()
        .zip(right.as_bytes())
        .fold(0_u8, |difference, (a, b)| difference | (*a ^ *b)) == 0
}

fn is_base64url_token(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.len())
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
        })
}

/// Redeems a single-use website ticket over the bounded native HTTPS transport.
/// The caller must atomically take the pending transaction before invoking this;
/// this function never retries and never installs cookies.
pub async fn exchange_handoff_ticket(
    endpoint: &str,
    integration_id: &str,
    origin: &str,
    state: &str,
    ticket: &str,
    now_unix_seconds: u64,
) -> Result<String, String> {
    let request = ExchangeRequest {
        protocol_version: 1,
        integration_id,
        origin,
        state,
        ticket,
    };
    let body = serde_json::to_vec(&request)
        .map_err(|_| "无法构造 Ticket Exchange 请求。".to_string())?;
    let response_body = crate::native_transport::post_json_exchange(
        endpoint,
        &body,
        MAX_EXCHANGE_RESPONSE_BYTES,
    ).await?;

    let response: ExchangeResponse = serde_json::from_slice(&response_body)
        .map_err(|_| "Ticket Exchange 响应 JSON 无效或包含未知字段。".to_string())?;
    validate_exchange_response(
        response,
        integration_id,
        origin,
        state,
        now_unix_seconds,
    )
}


/// Performs the one-shot session Bootstrap call and validates every cookie
/// against the website origin host. Cookie installation is a separate step.
fn validate_bootstrap_endpoint(endpoint: &str, expected_origin: &str) -> Result<String, String> {
    let expected = url::Url::parse(expected_origin)
        .map_err(|_| "原始网站 Origin 无效。".to_string())?;
    if expected.scheme() != "https"
        || expected.path() != "/"
        || expected.query().is_some()
        || expected.fragment().is_some()
        || !expected.username().is_empty()
        || expected.password().is_some()
    {
        return Err("原始网站 Origin 无效。".to_string());
    }

    let parsed = url::Url::parse(endpoint)
        .map_err(|_| "网站 Bootstrap endpoint 无效。".to_string())?;
    if parsed.scheme() != "https"
        || parsed.origin() != expected.origin()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.path() == "/"
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err("网站 Bootstrap endpoint 必须与原始网站 Origin 完全同源。".to_string());
    }

    parsed.host_str()
        .map(str::to_string)
        .ok_or_else(|| "网站 Bootstrap endpoint Host 无效。".to_string())
}

/// Performs the one-shot session Bootstrap call and validates every cookie
/// against the exact HTTPS website origin. Cookie installation is separate.
pub async fn bootstrap_session(
    endpoint: &str,
    expected_origin: &str,
    challenge: &str,
) -> Result<Vec<ValidatedSessionCookie>, String> {
    let expected_host = validate_bootstrap_endpoint(endpoint, expected_origin)?;
    if !is_base64url_token(challenge, 32, 512) {
        return Err("网站 Bootstrap challenge 格式无效。".to_string());
    }
    let request = BootstrapRequest { protocol_version: 1, challenge };
    let body = serde_json::to_vec(&request)
        .map_err(|_| "无法构造 Session Bootstrap 请求。".to_string())?;
    let headers = crate::native_transport::post_json_bootstrap(endpoint, &body).await?;
    validate_set_cookie_headers(&headers, &expected_host)
}

pub fn validate_exchange_response(
    response: ExchangeResponse,
    integration_id: &str,
    expected_origin: &str,
    expected_state: &str,
    now_unix_seconds: u64,
) -> Result<String, String> {
    if response.protocol_version != 1
        || response.audience != integration_id
        || response.origin != expected_origin
        || !constant_time_eq(&response.state, expected_state)
    {
        return Err("网站授权兑换响应与当前事务不匹配。".to_string());
    }

    if response.expires_at <= now_unix_seconds
        || response.expires_at > now_unix_seconds.saturating_add(MAX_CHALLENGE_TTL_SECONDS)
    {
        return Err("网站 Bootstrap challenge 已过期或有效期超限。".to_string());
    }

    if !is_base64url_token(&response.challenge, 32, 512) {
        return Err("网站 Bootstrap challenge 格式无效。".to_string());
    }

    Ok(response.challenge)
}

fn is_cookie_name_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-'
                | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'
        )
}

fn is_cookie_value_char(byte: u8) -> bool {
    byte == b'!'
        || (b'#'..=b'+').contains(&byte)
        || (b'-'..=b':').contains(&byte)
        || (b'<'..=b'[').contains(&byte)
        || (b']'..=b'~').contains(&byte)
}

/// Returns true only for globally routable unicast addresses suitable for
/// a future DNS-pinned HTTPS transport. This is a deny-by-default policy:
/// special-purpose and transition ranges are rejected even if an OS marks
/// them as globally reachable.
pub fn is_public_routable_ip(address: std::net::IpAddr) -> bool {
    match address {
        std::net::IpAddr::V4(ip) => {
            let [a, b, c, d] = ip.octets();
            !(a == 0
                || a == 10
                || a == 127
                || (a == 100 && (64..=127).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 0 && c == 2)
                || (a == 192 && b == 88 && c == 99)
                || (a == 192 && b == 168)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113)
                || a >= 224
                || (a == 255 && b == 255 && c == 255 && d == 255))
        }
        std::net::IpAddr::V6(ip) => {
            let octets = ip.octets();
            let in_global_unicast = (octets[0] & 0xe0) == 0x20; // 2000::/3
            let in_2001_special = octets[0] == 0x20
                && octets[1] == 0x01
                && ((octets[2] & 0xfe) == 0x00 || (octets[2] == 0x0d && octets[3] == 0xb8)); // 2001::/23 and 2001:db8::/32
            let in_6to4 = octets[0] == 0x20 && octets[1] == 0x02;
            let in_documentation = octets[0] == 0x3f && octets[1] == 0xff && (octets[2] & 0xf0) == 0x00; // 3fff::/20
            in_global_unicast && !in_2001_special && !in_6to4 && !in_documentation
        }
    }
}

/// Validates a complete DNS answer set. A mixed public/private answer is
/// rejected as a whole rather than selecting only its public members.
pub fn validate_dns_answers(
    addresses: &[std::net::IpAddr],
) -> Result<Vec<std::net::IpAddr>, String> {
    if addresses.is_empty() || addresses.iter().any(|address| !is_public_routable_ip(*address)) {
        return Err("网站域名解析结果包含非公网地址，已拒绝连接。".to_string());
    }
    let mut unique = Vec::new();
    for address in addresses {
        if !unique.contains(address) {
            unique.push(*address);
        }
    }
    Ok(unique)
}

fn is_canonical_dns_host(host: &str) -> bool {
    if host.is_empty()
        || host.len() > 253
        || !host.is_ascii()
        || host.ends_with('.')
        || host.parse::<std::net::IpAddr>().is_ok()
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

pub fn validate_set_cookie_headers(
    headers: &[String],
    expected_host: &str,
) -> Result<Vec<ValidatedSessionCookie>, String> {
    if !is_canonical_dns_host(expected_host) {
        return Err("网站会话 Cookie 的目标 Host 无效。".to_string());
    }
    if headers.is_empty() || headers.len() > MAX_SET_COOKIE_HEADERS {
        return Err("网站会话 Cookie 数量无效。".to_string());
    }

    let mut cookies = Vec::with_capacity(headers.len());
    let mut names = HashSet::new();

    for header in headers {
        if header.is_empty()
            || header.len() > MAX_SET_COOKIE_HEADER_BYTES
            || header.bytes().any(|byte| byte.is_ascii_control() && byte != b'\t')
        {
            return Err("网站会话 Cookie 响应头无效。".to_string());
        }

        let mut parts = header.split(';');
        let pair = parts.next().unwrap_or("").trim();
        let (name, value) = pair
            .split_once('=')
            .ok_or_else(|| "网站会话 Cookie 缺少名称或值。".to_string())?;
        if name.is_empty()
            || !name.bytes().all(is_cookie_name_char)
            || value.is_empty()
            || !value.bytes().all(is_cookie_value_char)
            || !names.insert(name.to_ascii_lowercase())
        {
            return Err("网站会话 Cookie 名称、值或重复项无效。".to_string());
        }

        let mut secure = false;
        let mut http_only = false;
        let mut path: Option<String> = None;
        let mut max_age: Option<u64> = None;
        let mut same_site: Option<SameSite> = None;
        let mut seen_attributes = HashSet::new();

        for raw_attribute in parts {
            let attribute = raw_attribute.trim();
            if attribute.is_empty() {
                return Err("网站会话 Cookie 包含空属性。".to_string());
            }
            let (key, attribute_value) = match attribute.split_once('=') {
                Some((key, value)) => (key.trim().to_ascii_lowercase(), Some(value.trim())),
                None => (attribute.to_ascii_lowercase(), None),
            };
            if !seen_attributes.insert(key.clone()) {
                return Err("网站会话 Cookie 包含重复属性。".to_string());
            }

            match key.as_str() {
                "secure" if attribute_value.is_none() => secure = true,
                "httponly" if attribute_value.is_none() => http_only = true,
                "path" => {
                    let value = attribute_value.ok_or_else(|| "Cookie Path 缺失。".to_string())?;
                    if !value.starts_with('/') || value.bytes().any(|byte| byte.is_ascii_control() || byte == b';') {
                        return Err("Cookie Path 无效。".to_string());
                    }
                    path = Some(value.to_string());
                }
                "max-age" => {
                    let value = attribute_value.ok_or_else(|| "Cookie Max-Age 缺失。".to_string())?;
                    let seconds = value.parse::<u64>().map_err(|_| "Cookie Max-Age 无效。".to_string())?;
                    if seconds == 0 || seconds > MAX_SESSION_COOKIE_AGE_SECONDS {
                        return Err("Cookie Max-Age 超出允许范围。".to_string());
                    }
                    max_age = Some(seconds);
                }
                "samesite" => {
                    same_site = Some(match attribute_value.unwrap_or("").to_ascii_lowercase().as_str() {
                        "lax" => SameSite::Lax,
                        "strict" => SameSite::Strict,
                        _ => return Err("Cookie SameSite 只允许 Lax 或 Strict。".to_string()),
                    });
                }
                // Domain is deliberately forbidden: the website must issue a host-only cookie.
                // Expires is rejected; this protocol requires a bounded Max-Age.
                // Partitioned, Priority and unknown extensions fail closed.
                _ => return Err("网站会话 Cookie 包含不支持的属性。".to_string()),
            }
        }

        if !secure || !http_only {
            return Err("网站会话 Cookie 必须同时设置 Secure 和 HttpOnly。".to_string());
        }
        let path = path.ok_or_else(|| "网站会话 Cookie 必须显式设置 Path。".to_string())?;
        let max_age_seconds = max_age.ok_or_else(|| "网站会话 Cookie 必须显式设置 Max-Age。".to_string())?;
        let same_site = same_site.ok_or_else(|| "网站会话 Cookie 必须显式设置 SameSite。".to_string())?;

        if name.starts_with("__Host-") && path != "/" {
            return Err("__Host- Cookie 必须使用 Path=/。".to_string());
        }
        if name.starts_with("__Secure-") && !secure {
            return Err("__Secure- Cookie 必须设置 Secure。".to_string());
        }

        cookies.push(ValidatedSessionCookie {
            host: expected_host.to_string(),
            host_only: true,
            name: name.to_string(),
            value: value.to_string(),
            path,
            max_age_seconds,
            same_site,
        });
    }

    Ok(cookies)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exchange_response() -> ExchangeResponse {
        ExchangeResponse {
            protocol_version: 1,
            audience: "integration-123".to_string(),
            origin: "https://app.example.com".to_string(),
            state: "oauth-state-123".to_string(),
            expires_at: 1_700_000_060,
            challenge: "A".repeat(48),
        }
    }

    #[test]
    fn serializes_v1_exchange_and_bootstrap_requests_with_closed_field_sets() {
        let ticket = "A".repeat(32);
        let exchange = ExchangeRequest {
            protocol_version: 1,
            integration_id: "integration-123",
            origin: "https://app.example.com",
            state: "oauth-state-123",
            ticket: &ticket,
        };
        let exchange_json = serde_json::to_value(&exchange).unwrap();
        assert_eq!(exchange_json.as_object().unwrap().len(), 5);
        assert_eq!(exchange_json["protocol_version"], 1);
        assert_eq!(exchange_json["integration_id"], "integration-123");
        assert_eq!(exchange_json["origin"], "https://app.example.com");
        assert_eq!(exchange_json["state"], "oauth-state-123");
        assert_eq!(exchange_json["ticket"].as_str().unwrap().len(), 32);

        let challenge = "B".repeat(32);
        let bootstrap = BootstrapRequest {
            protocol_version: 1,
            challenge: &challenge,
        };
        let bootstrap_json = serde_json::to_value(&bootstrap).unwrap();
        assert_eq!(bootstrap_json.as_object().unwrap().len(), 2);
        assert_eq!(bootstrap_json["protocol_version"], 1);
        assert_eq!(bootstrap_json["challenge"].as_str().unwrap().len(), 32);
    }

    #[test]
    fn accepts_exchange_response_bound_to_integration_origin_state_and_short_expiry() {
        let challenge = validate_exchange_response(
            exchange_response(),
            "integration-123",
            "https://app.example.com",
            "oauth-state-123",
            1_700_000_000,
        ).unwrap();
        assert_eq!(challenge.len(), 48);
    }

    #[test]
    fn rejects_exchange_response_with_wrong_audience_origin_state_or_expiry() {
        let mut response = exchange_response();
        response.audience = "another-integration".to_string();
        assert!(validate_exchange_response(response, "integration-123", "https://app.example.com", "oauth-state-123", 1_700_000_000).is_err());

        let mut response = exchange_response();
        response.origin = "https://evil.example.com".to_string();
        assert!(validate_exchange_response(response, "integration-123", "https://app.example.com", "oauth-state-123", 1_700_000_000).is_err());

        let mut response = exchange_response();
        response.expires_at = 1_700_000_121;
        assert!(validate_exchange_response(response, "integration-123", "https://app.example.com", "oauth-state-123", 1_700_000_000).is_err());
    }

    #[test]
    fn bootstrap_endpoint_must_match_exact_website_origin() {
        assert_eq!(
            validate_bootstrap_endpoint(
                "https://app.example.com/api/session/bootstrap",
                "https://app.example.com",
            ).unwrap(),
            "app.example.com",
        );
        assert_eq!(
            validate_bootstrap_endpoint(
                "https://app.example.com:8443/api/session/bootstrap",
                "https://app.example.com:8443",
            ).unwrap(),
            "app.example.com",
        );
        for (endpoint, origin) in [
            ("http://app.example.com/api/session/bootstrap", "https://app.example.com"),
            ("https://example.com/api/session/bootstrap", "https://app.example.com"),
            ("https://sub.app.example.com/api/session/bootstrap", "https://app.example.com"),
            ("https://app.example.com:8443/api/session/bootstrap", "https://app.example.com"),
            ("https://user@app.example.com/api/session/bootstrap", "https://app.example.com"),
            ("https://app.example.com/", "https://app.example.com"),
            ("https://app.example.com/api/session/bootstrap?next=/", "https://app.example.com"),
        ] {
            assert!(validate_bootstrap_endpoint(endpoint, origin).is_err(), "{endpoint} vs {origin}");
        }
        assert!(validate_bootstrap_endpoint(
            "https://app.example.com/api/session/bootstrap",
            "http://app.example.com",
        ).is_err());
    }

    #[test]
    fn accepts_host_only_secure_http_only_cookie_with_bounded_lifetime() {
        let headers = vec![
            "GPSESSION=opaque_cookie_value; Path=/; Max-Age=3600; Secure; HttpOnly; SameSite=Lax".to_string()
        ];
        let cookies = validate_set_cookie_headers(&headers, "app.example.com").unwrap();
        assert_eq!(cookies.len(), 1);
        assert_eq!(cookies[0].host, "app.example.com");
        assert!(cookies[0].host_only);
        assert_eq!(cookies[0].name, "GPSESSION");
        assert_eq!(cookies[0].max_age_seconds, 3600);
        assert_eq!(cookies[0].same_site, SameSite::Lax);
        assert!(validate_set_cookie_headers(&headers, "example.com").is_ok());
        assert!(validate_set_cookie_headers(&headers, "sub.app.example.com").is_ok());
    }

    #[test]
    fn rejects_domain_cookie_missing_flags_and_unsafe_attributes() {
        for header in [
            "GPSESSION=x; Domain=example.com; Path=/; Max-Age=60; Secure; HttpOnly; SameSite=Lax",
            "GPSESSION=x; Path=/; Max-Age=60; HttpOnly; SameSite=Lax",
            "GPSESSION=x; Path=/; Max-Age=60; Secure; HttpOnly; SameSite=None",
            "GPSESSION=x; Path=/; Max-Age=60; Secure; HttpOnly; SameSite=Lax; Partitioned",
            "GPSESSION=x; Path=/; Max-Age=99999999; Secure; HttpOnly; SameSite=Lax",
            "GPSESSION=x; Path=/; Max-Age=60; Secure; HttpOnly; SameSite=Lax; Unknown=1",
        ] {
            assert!(validate_set_cookie_headers(&[header.to_string()], "app.example.com").is_err(), "{header}");
        }
    }

    #[test]
    fn rejects_empty_or_mixed_dns_answer_sets_and_deduplicates_public_answers() {
        assert!(validate_dns_answers(&[]).is_err());
        let mixed = vec![
            "8.8.8.8".parse().unwrap(),
            "127.0.0.1".parse().unwrap(),
        ];
        assert!(validate_dns_answers(&mixed).is_err());

        let public = vec![
            "8.8.8.8".parse().unwrap(),
            "1.1.1.1".parse().unwrap(),
            "8.8.8.8".parse().unwrap(),
        ];
        let validated = validate_dns_answers(&public).unwrap();
        assert_eq!(validated.len(), 2);
    }

    #[test]
    fn accepts_only_public_unicast_ip_addresses_for_future_dns_pinning() {
        for address in [
            "8.8.8.8", "1.1.1.1", "2606:4700:4700::1111",
        ] {
            assert!(is_public_routable_ip(address.parse().unwrap()), "{address}");
        }
        for address in [
            "0.0.0.0", "10.0.0.1", "100.64.0.1", "127.0.0.1",
            "169.254.1.1", "172.16.0.1", "192.0.2.1", "192.168.1.1",
            "198.18.0.1", "198.51.100.1", "203.0.113.1", "224.0.0.1",
            "255.255.255.255", "::1", "::", "fc00::1", "fe80::1",
            "2001:db8::1", "2001:20::1", "2002::1", "3fff::1",
        ] {
            assert!(!is_public_routable_ip(address.parse().unwrap()), "{address}");
        }
    }

    #[test]
    fn rejects_noncanonical_cookie_target_hosts() {
        for host in ["", "localhost", "127.0.0.1", "app.example.com.", "bad..example.com", "-bad.example.com", "bad-.example.com"] {
            assert!(validate_set_cookie_headers(
                &["GPSESSION=x; Path=/; Max-Age=60; Secure; HttpOnly; SameSite=Lax".to_string()],
                host,
            ).is_err(), "{host}");
        }
    }

    #[test]
    fn rejects_duplicate_cookie_names_and_attributes() {
        let duplicate_names = vec![
            "GPSESSION=one; Path=/; Max-Age=60; Secure; HttpOnly; SameSite=Lax".to_string(),
            "gpsession=two; Path=/; Max-Age=60; Secure; HttpOnly; SameSite=Lax".to_string(),
        ];
        assert!(validate_set_cookie_headers(&duplicate_names, "app.example.com").is_err());

        let duplicate_attributes = vec![
            "GPSESSION=x; Path=/; Path=/admin; Max-Age=60; Secure; HttpOnly; SameSite=Lax".to_string()
        ];
        assert!(validate_set_cookie_headers(&duplicate_attributes, "app.example.com").is_err());
    }

    #[test]
    fn enforces_host_prefix_path_and_cookie_header_count() {
        let host_cookie = vec![
            "__Host-GPSESSION=x; Path=/admin; Max-Age=60; Secure; HttpOnly; SameSite=Strict".to_string()
        ];
        assert!(validate_set_cookie_headers(&host_cookie, "app.example.com").is_err());

        let too_many = vec!["x=y; Path=/; Max-Age=60; Secure; HttpOnly; SameSite=Lax".to_string(); MAX_SET_COOKIE_HEADERS + 1];
        assert!(validate_set_cookie_headers(&too_many, "app.example.com").is_err());
    }
}
