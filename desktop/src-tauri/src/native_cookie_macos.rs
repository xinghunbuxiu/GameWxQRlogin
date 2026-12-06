//! macOS-only prototype for installing website-issued session cookies.
//!
//! This module is deliberately not connected to the OAuth coordinator.
//! It uses the exact originating WebviewWindow supplied by the caller and
//! maps the validated host-only cookie to Apple's documented exact-host
//! representation: Domain without a leading dot. Runtime HTTP scope tests
//! are still required before this adapter can be enabled in production.

use crate::native_session::{SameSite, ValidatedSessionCookie};
use tauri::{
    webview::{
        cookie::{time::Duration as CookieDuration, Cookie, SameSite as CookieSameSite},
        WebviewWindow,
    },
    Runtime,
};
use url::Url;

fn expected_https_host(origin: &str) -> Result<String, String> {
    let parsed = Url::parse(origin).map_err(|_| "原始网站 Origin 无效。".to_string())?;
    if parsed.scheme() != "https"
        || parsed.path() != "/"
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("Cookie 目标必须是规范 HTTPS Origin。".to_string());
    }
    parsed
        .host_str()
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| "Cookie 目标 Host 无效。".to_string())
}

fn build_exact_host_cookie(cookie: &ValidatedSessionCookie, expected_host: &str) -> Result<Cookie<'static>, String> {
    // The current Tauri/Wry mapping must populate a concrete Domain value.
    // That cannot preserve the cookie-prefix invariant that __Host- cookies
    // have no Domain attribute at all. Fail closed rather than silently
    // weakening a server-issued __Host- cookie.
    if cookie.name.to_ascii_lowercase().starts_with("__host-")
        || !cookie.host_only
        || !cookie.host.eq_ignore_ascii_case(expected_host)
        || cookie.host.is_empty()
        || cookie.host.starts_with('.')
        || cookie.path.is_empty()
        || !cookie.path.starts_with('/')
        || cookie.max_age_seconds == 0
        || cookie.max_age_seconds > crate::native_session::MAX_SESSION_COOKIE_AGE_SECONDS
    {
        return Err("macOS Cookie 属性不符合 host-only 安装要求。".to_string());
    }

    let name = cookie.name.clone();
    let value = cookie.value.clone();
    let host = cookie.host.clone();
    let path = cookie.path.clone();
    let same_site = match cookie.same_site {
        SameSite::Lax => CookieSameSite::Lax,
        SameSite::Strict => CookieSameSite::Strict,
    };
    let max_age = i64::try_from(cookie.max_age_seconds)
        .map_err(|_| "Cookie 有效期超出平台支持范围。".to_string())?;

    // Apple documents that a domain without a leading dot is restricted to
    // that exact host. Do not pass an empty domain or a parent-domain suffix.
    Ok(Cookie::build((name, value))
        .domain(host)
        .path(path)
        .secure(true)
        .http_only(true)
        .same_site(same_site)
        .max_age(CookieDuration::seconds(max_age))
        .build())
}

fn deletion_cookie(name: &str, host: &str, path: &str) -> Cookie<'static> {
    Cookie::build((name.to_string(), String::new()))
        .domain(host.to_string())
        .path(path.to_string())
        .secure(true)
        .http_only(true)
        .max_age(CookieDuration::ZERO)
        .build()
}

/// Installs validated cookies into exactly the supplied WebviewWindow.
///
/// If a later cookie fails to install, previously installed cookies from this
/// batch are deleted on a best-effort basis. This function does not read or
/// export existing cookies and is not yet called by the production flow.
pub fn install_host_only_cookies<R: Runtime>(
    webview: &WebviewWindow<R>,
    expected_origin: &str,
    cookies: &[ValidatedSessionCookie],
) -> Result<(), String> {
    let expected_host = expected_https_host(expected_origin)?;
    if cookies.is_empty() || cookies.len() > crate::native_session::MAX_SET_COOKIE_HEADERS {
        return Err("待安装的会话 Cookie 数量无效。".to_string());
    }

    let mut prepared = Vec::with_capacity(cookies.len());
    let mut names = std::collections::HashSet::new();
    for cookie in cookies {
        if !cookie.host.eq_ignore_ascii_case(&expected_host)
            || !names.insert(cookie.name.to_ascii_lowercase())
        {
            return Err("Cookie Host 或名称与原始网站不匹配。".to_string());
        }
        prepared.push(build_exact_host_cookie(cookie, &expected_host)?);
    }

    let mut installed: Vec<(String, String)> = Vec::new();
    for cookie in prepared {
        let name = cookie.name().to_string();
        let path = cookie.path().unwrap_or("/").to_string();
        if webview.set_cookie(cookie).is_err() {
            let mut rollback_failed = false;
            for (installed_name, installed_path) in installed.iter().rev() {
                let removal = deletion_cookie(installed_name, &expected_host, installed_path);
                if webview.delete_cookie(removal).is_err() {
                    rollback_failed = true;
                }
            }
            return Err(if rollback_failed {
                "macOS Cookie 安装失败，且部分回滚未能确认；会话必须视为无效。".to_string()
            } else {
                "macOS Cookie 安装失败，已尝试回滚本批次安装。".to_string()
            });
        }
        installed.push((name, path));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_session::SameSite;

    fn cookie(host: &str) -> ValidatedSessionCookie {
        ValidatedSessionCookie {
            host: host.to_string(),
            host_only: true,
            name: "__Host-gamepilot_session".to_string(),
            value: "opaque-secret-value".to_string(),
            path: "/".to_string(),
            max_age_seconds: 600,
            same_site: SameSite::Lax,
        }
    }

    #[test]
    fn apple_cookie_mapping_uses_exact_host_without_leading_dot() {
        let built = build_exact_host_cookie(&cookie("login.example.com"), "login.example.com").unwrap();
        assert_eq!(built.domain(), Some("login.example.com"));
        assert_eq!(built.path(), Some("/"));
        assert_eq!(built.secure(), Some(true));
        assert_eq!(built.http_only(), Some(true));
        assert_eq!(built.same_site(), Some(CookieSameSite::Lax));
        assert!(!built.domain().unwrap().starts_with('.'));
    }

    #[test]
    fn rejects_host_prefix_parent_domain_and_non_host_only_cookie() {
        let mut host_prefix = cookie("login.example.com");
        host_prefix.name = "__Host-gamepilot_session".to_string();
        assert!(build_exact_host_cookie(&host_prefix, "login.example.com").is_err());

        let mut parent = cookie("login.example.com");
        parent.host = "example.com".to_string();
        assert!(build_exact_host_cookie(&parent, "login.example.com").is_err());

        let mut domain_cookie = cookie("login.example.com");
        domain_cookie.host_only = false;
        assert!(build_exact_host_cookie(&domain_cookie, "login.example.com").is_err());
    }

    #[test]
    fn rejects_invalid_origin_and_mismatched_cookie_host() {
        assert!(expected_https_host("http://login.example.com/").is_err());
        assert!(expected_https_host("https://login.example.com/path").is_err());

        let expected = expected_https_host("https://login.example.com/").unwrap();
        let value = cookie("other.example.com");
        assert!(build_exact_host_cookie(&value, &expected).is_err());
    }
}
