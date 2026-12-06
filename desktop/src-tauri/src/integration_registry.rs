use serde::{Deserialize, Serialize};
use sha2::Digest;
use tauri::{AppHandle, Manager};
use url::{Host, Url};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

static REGISTRY_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn registry_guard() -> Result<std::sync::MutexGuard<'static, ()>, String> {
    REGISTRY_LOCK.get_or_init(|| Mutex::new(())).lock()
        .map_err(|_| "网站集成配置锁异常，已拒绝操作。".to_string())
}

const FILE_NAME: &str = "site-integrations.json";
const MAX_REGISTRY_BYTES: u64 = 256 * 1024;
const MAX_INTEGRATIONS: usize = 100;

fn default_integration_version() -> u64 { 1 }

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteIntegration {
    pub id: String,
    pub origin: String,
    pub exchange_endpoint: String,
    pub session_bootstrap_endpoint: String,
    pub created_at: u128,
    pub updated_at: u128,
    #[serde(default = "default_integration_version")]
    pub version: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSiteIntegration {
    pub origin: String,
    pub exchange_endpoint: String,
    pub session_bootstrap_endpoint: String,
}

fn now_millis() -> Result<u128, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .map_err(|_| "系统时间无效，无法保存网站集成配置。".to_string())
}

fn registry_path(app: &AppHandle) -> Result<PathBuf, String> {
    let directory = app.path().app_config_dir()
        .map_err(|error| format!("无法定位 GamePilot 配置目录：{error}"))?;
    fs::create_dir_all(&directory)
        .map_err(|error| format!("无法创建 GamePilot 配置目录：{error}"))?;
    Ok(directory.join(FILE_NAME))
}

fn is_public_dns_host(host: &str) -> bool {
    let normalized = host.trim_end_matches('.').to_ascii_lowercase();
    if normalized.is_empty()
        || normalized == "localhost"
        || normalized.ends_with(".localhost")
        || normalized.ends_with(".local")
        || normalized.ends_with(".internal")
        || normalized.ends_with(".home")
        || normalized.ends_with(".lan")
        || normalized.ends_with(".test")
        || normalized.ends_with(".invalid")
        || normalized.ends_with(".example")
    {
        return false;
    }

    match normalized.parse::<std::net::IpAddr>() {
        Ok(_) => false,
        Err(_) => normalized.split('.').count() >= 2
            && normalized.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && label.chars().all(|character| {
                        character.is_ascii_alphanumeric() || character == '-'
                    })
                    && !label.starts_with('-')
                    && !label.ends_with('-')
            }),
    }
}

fn parse_https_url(value: &str, label: &str) -> Result<Url, String> {
    let parsed = Url::parse(value.trim())
        .map_err(|_| format!("{label}格式无效。"))?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(format!("{label}必须是无凭据、无查询参数和片段的 HTTPS 地址。"));
    }

    match parsed.host() {
        Some(Host::Domain(host)) if is_public_dns_host(host) => Ok(parsed),
        _ => Err(format!("{label}必须使用公开 DNS 域名，不能使用 IP 字面量或本机/私有主机名。")),
    }
}

fn validate_input(input: &SaveSiteIntegration) -> Result<(String, String, String), String> {
    let origin_url = parse_https_url(&input.origin, "网站 Origin")?;
    if origin_url.path() != "/" {
        return Err("网站 Origin 只能包含协议、主机名和端口，不能包含路径。".to_string());
    }
    let origin = origin_url.origin().ascii_serialization();

    let exchange = parse_https_url(&input.exchange_endpoint, "票据兑换接口")?;
    if exchange.path() == "/" {
        return Err("票据兑换接口必须填写明确的 API 路径。".to_string());
    }

    let bootstrap = parse_https_url(&input.session_bootstrap_endpoint, "会话建立接口")?;
    if bootstrap.origin() != origin_url.origin() {
        return Err("会话建立接口必须与网站 Origin 同源。".to_string());
    }
    if bootstrap.path() == "/" {
        return Err("会话建立接口必须填写明确的 API 路径。".to_string());
    }

    Ok((origin, exchange.to_string(), bootstrap.to_string()))
}

fn read_registry(path: &PathBuf) -> Result<Vec<SiteIntegration>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let metadata = fs::metadata(path)
        .map_err(|error| format!("无法读取网站集成配置：{error}"))?;
    if metadata.len() > MAX_REGISTRY_BYTES {
        return Err("网站集成配置文件超过安全大小限制，已拒绝读取。".to_string());
    }
    let bytes = fs::read(path)
        .map_err(|error| format!("无法读取网站集成配置：{error}"))?;
    let records: Vec<SiteIntegration> = serde_json::from_slice(&bytes)
        .map_err(|_| "网站集成配置文件损坏，已拒绝覆盖；请先备份并修复配置。".to_string())?;
    if records.len() > MAX_INTEGRATIONS {
        return Err("网站集成数量超过安全限制。".to_string());
    }
    let mut seen_ids = HashSet::with_capacity(records.len());
    let mut seen_origins = HashSet::with_capacity(records.len());
    for record in &records {
        let input = SaveSiteIntegration {
            origin: record.origin.clone(),
            exchange_endpoint: record.exchange_endpoint.clone(),
            session_bootstrap_endpoint: record.session_bootstrap_endpoint.clone(),
        };
        let (origin, exchange, bootstrap) = validate_input(&input)?;
        if origin != record.origin
            || exchange != record.exchange_endpoint
            || bootstrap != record.session_bootstrap_endpoint
            || record.id.len() != 64
            || !record.id.bytes().all(|byte| byte.is_ascii_hexdigit())
            || record.version == 0
            || record.created_at > record.updated_at
            || !seen_ids.insert(record.id.as_str())
            || !seen_origins.insert(record.origin.as_str())
        {
            return Err("网站集成配置未通过原生安全校验，已拒绝使用。".to_string());
        }
    }
    Ok(records)
}

fn write_registry(path: &PathBuf, records: &[SiteIntegration]) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(records)
        .map_err(|error| format!("无法序列化网站集成配置：{error}"))?;
    if bytes.len() as u64 > MAX_REGISTRY_BYTES {
        return Err("网站集成配置超过安全大小限制。".to_string());
    }

    let temporary = path.with_extension("json.tmp");
    let mut file = fs::File::create(&temporary)
        .map_err(|error| format!("无法写入网站集成临时配置：{error}"))?;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|error| format!("无法持久化网站集成配置：{error}"))?;
    #[cfg(not(windows))]
    fs::rename(&temporary, path)
        .map_err(|error| format!("无法原子更新网站集成配置：{error}"))?;

    // Windows does not replace an existing destination with std::fs::rename.
    // Keep a rollback copy while swapping the completed temporary file.
    #[cfg(windows)]
    {
        let backup = path.with_extension("json.bak");
        if backup.exists() {
            fs::remove_file(&backup)
                .map_err(|error| format!("无法清理旧配置备份：{error}"))?;
        }
        let had_previous = path.exists();
        if had_previous {
            fs::rename(path, &backup)
                .map_err(|error| format!("无法备份旧网站集成配置：{error}"))?;
        }
        if let Err(error) = fs::rename(&temporary, path) {
            if had_previous {
                let _ = fs::rename(&backup, path);
            }
            return Err(format!("无法替换网站集成配置：{error}"));
        }
        if had_previous {
            let _ = fs::remove_file(&backup);
        }
    }
    Ok(())
}

/// Resolve a configured integration from its normalized HTTPS origin.
/// Callers must still pin the returned ID and version in their pending transaction
/// and re-resolve it immediately before consuming that transaction.
fn normalize_integration_origin(origin: &str) -> Result<String, String> {
    let parsed = parse_https_url(origin, "网站 Origin")?;
    if parsed.path() != "/" || parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("网站 Origin 格式无效。".to_string());
    }
    Ok(parsed.origin().ascii_serialization())
}

pub fn find_site_integration_by_origin(
    app: &AppHandle,
    origin: &str,
) -> Result<Option<SiteIntegration>, String> {
    let normalized_origin = normalize_integration_origin(origin)?;
    let _guard = registry_guard()?;
    let records = read_registry(&registry_path(app)?)?;
    Ok(records.into_iter().find(|record| record.origin == normalized_origin))
}

#[tauri::command]
pub fn list_site_integrations(app: AppHandle) -> Result<Vec<SiteIntegration>, String> {
    let _guard = registry_guard()?;
    read_registry(&registry_path(&app)?)
}

#[tauri::command]
pub fn save_site_integration(
    app: AppHandle,
    input: SaveSiteIntegration,
) -> Result<Vec<SiteIntegration>, String> {
    let (origin, exchange_endpoint, session_bootstrap_endpoint) = validate_input(&input)?;
    let _guard = registry_guard()?;
    let path = registry_path(&app)?;
    let mut records = read_registry(&path)?;
    let timestamp = now_millis()?;

    if let Some(existing) = records.iter_mut().find(|record| record.origin == origin) {
        existing.exchange_endpoint = exchange_endpoint;
        existing.session_bootstrap_endpoint = session_bootstrap_endpoint;
        existing.updated_at = timestamp;
        existing.version = existing.version.checked_add(1)
            .ok_or_else(|| "网站集成版本号溢出，已拒绝更新。".to_string())?;
    } else {
        if records.len() >= MAX_INTEGRATIONS {
            return Err(format!("最多只能登记 {MAX_INTEGRATIONS} 个网站集成。"));
        }
        let id_material = format!("{origin}:{timestamp}:{}", records.len());
        let digest = sha2::Sha256::digest(id_material.as_bytes());
        let id = digest.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join("");
        records.push(SiteIntegration {
            id,
            origin,
            exchange_endpoint,
            session_bootstrap_endpoint,
            created_at: timestamp,
            updated_at: timestamp,
            version: 1,
        });
    }

    write_registry(&path, &records)?;
    Ok(records)
}

#[tauri::command]
pub fn delete_site_integration(
    app: AppHandle,
    id: String,
) -> Result<Vec<SiteIntegration>, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("网站集成 ID 无效。".to_string());
    }
    let _guard = registry_guard()?;
    let path = registry_path(&app)?;
    let mut records = read_registry(&path)?;
    let previous_length = records.len();
    records.retain(|record| record.id != id);
    if records.len() == previous_length {
        return Err("未找到要删除的网站集成。".to_string());
    }
    write_registry(&path, &records)?;
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(origin: &str, exchange: &str, bootstrap: &str) -> SaveSiteIntegration {
        SaveSiteIntegration {
            origin: origin.to_string(),
            exchange_endpoint: exchange.to_string(),
            session_bootstrap_endpoint: bootstrap.to_string(),
        }
    }

    #[test]
    fn normalizes_registered_origin_and_rejects_non_origin_urls() {
        assert_eq!(normalize_integration_origin("https://APP.example.com:443/").unwrap(), "https://app.example.com");
        assert!(normalize_integration_origin("https://app.example.com/path").is_err());
        assert!(normalize_integration_origin("https://app.example.com/?tenant=1").is_err());
        assert!(normalize_integration_origin("http://app.example.com/").is_err());
        assert!(normalize_integration_origin("https://127.0.0.1/").is_err());
    }

    #[test]
    fn accepts_valid_same_origin_bootstrap_and_https_exchange() {
        let value = input(
            "https://app.example.com",
            "https://api.example.net/gamepilot/exchange",
            "https://app.example.com/gamepilot/bootstrap",
        );
        let (origin, exchange, bootstrap) = validate_input(&value).unwrap();
        assert_eq!(origin, "https://app.example.com");
        assert_eq!(exchange, value.exchange_endpoint);
        assert_eq!(bootstrap, value.session_bootstrap_endpoint);
    }

    #[test]
    fn rejects_http_credentials_query_fragment_and_private_hosts() {
        assert!(parse_https_url("http://app.example.com/x", "endpoint").is_err());
        assert!(parse_https_url("https://user:pass@app.example.com/x", "endpoint").is_err());
        assert!(parse_https_url("https://app.example.com/x?token=a", "endpoint").is_err());
        assert!(parse_https_url("https://app.example.com/x#fragment", "endpoint").is_err());
        assert!(parse_https_url("https://127.0.0.1/x", "endpoint").is_err());
        assert!(parse_https_url("https://localhost/x", "endpoint").is_err());
        assert!(parse_https_url("https://service.internal/x", "endpoint").is_err());
    }

    #[test]
    fn rejects_cross_origin_bootstrap_and_root_endpoints() {
        assert!(validate_input(&input(
            "https://app.example.com",
            "https://api.example.net/exchange",
            "https://other.example.com/bootstrap",
        )).is_err());
        assert!(validate_input(&input(
            "https://app.example.com",
            "https://api.example.net/",
            "https://app.example.com/bootstrap",
        )).is_err());
    }

    #[test]
    fn rejects_single_label_and_reserved_test_domains() {
        assert!(!is_public_dns_host("intranet"));
        assert!(!is_public_dns_host("service.example.test"));
        assert!(!is_public_dns_host("mybox.local"));
        assert!(is_public_dns_host("app.example.com"));
    }
}
