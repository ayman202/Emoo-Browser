use bytes::Bytes;
use emoo_shield::EmooShield;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::sync::RwLock;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NetError {
    #[error("رابط غير صالح أو بروتوكول غير مدعوم: {0}")]
    InvalidUrl(String),
    #[error("تم منع الوصول لعنوان داخلي لحماية المستخدم (SSRF Guard): {0}")]
    BlockedPrivateHost(String),
    #[error("تم حظر الطلب بواسطة درع Emoo: {0}")]
    BlockedByShield(String),
    #[error("تجاوز حجم الاستجابة الحد الأقصى ({0} bytes)")]
    PayloadTooLarge(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpProtocol {
    Http3Quic,
    Http2,
    Http11,
}

/// إعدادات تفاوض TLS/ALPN الجاهزة للربط مع rustls وquinn (HTTP/3) وhyper (HTTP/2)
#[derive(Debug, Clone)]
pub struct TlsAlpnConfig {
    pub tls_versions: Vec<&'static str>,
    pub alpn_protocols: Vec<&'static str>,
    pub enable_early_data_0rtt: bool,
    pub strict_cert_verification: bool,
}

impl Default for TlsAlpnConfig {
    fn default() -> Self {
        Self {
            tls_versions: vec!["TLSv1.3", "TLSv1.2"],
            alpn_protocols: vec!["h3", "h2", "http/1.1"],
            enable_early_data_0rtt: true,
            strict_cert_verification: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NetworkPolicy {
    pub data_saver: bool,
    pub battery_saver: bool,
    pub max_response_bytes: usize,
    pub request_timeout: Duration,
    pub enforce_https: bool,
    pub accept_encoding: &'static str,
    pub tls: TlsAlpnConfig,
}

impl Default for NetworkPolicy {
    fn default() -> Self {
        Self {
            data_saver: false,
            battery_saver: false,
            max_response_bytes: 8 * 1024 * 1024,
            request_timeout: Duration::from_secs(11),
            enforce_https: true,
            accept_encoding: "br, gzip, deflate",
            tls: TlsAlpnConfig::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CachedEntry {
    pub body: Bytes,
    pub content_type: String,
    pub etag: Option<String>,
    pub expires_at: Instant,
    pub protocol: HttpProtocol,
}

/// فحص صريح لمنع استهداف الشبكة المحلية أو الميتاداتا الداخلية (SSRF Guard)
pub fn is_private_host(host: &str) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower == "metadata.google.internal"
    {
        return true;
    }
    if let Ok(ip) = lower.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_multicast()
            }
            IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified() || v6.is_multicast(),
        };
    }
    false
}

/// استخراج max-age من ترويسة Cache-Control
pub fn parse_cache_max_age(header_value: &str) -> Option<Duration> {
    if header_value.to_ascii_lowercase().contains("no-store") {
        return None;
    }
    for part in header_value.split(',') {
        let trimmed = part.trim().to_ascii_lowercase();
        if let Some(secs) = trimmed.strip_prefix("max-age=") {
            if let Ok(n) = secs.parse::<u64>() {
                return Some(Duration::from_secs(n));
            }
        }
    }
    None
}

/// تفاوض اختيار أسرع بروتوكول متاح حسب دعم الخادم عبر ALPN
pub fn negotiate_protocol(server_alpn: &[&str], config: &TlsAlpnConfig) -> HttpProtocol {
    for pref in &config.alpn_protocols {
        if server_alpn.contains(pref) {
            return match *pref {
                "h3" => HttpProtocol::Http3Quic,
                "h2" => HttpProtocol::Http2,
                _ => HttpProtocol::Http11,
            };
        }
    }
    HttpProtocol::Http11
}

pub struct EmooHttpClient {
    pub policy: NetworkPolicy,
    cache: Arc<RwLock<HashMap<String, CachedEntry>>>,
    preconnect_origins: Arc<RwLock<Vec<String>>>,
    bytes_saved: Arc<RwLock<u64>>,
}

impl EmooHttpClient {
    pub fn new(policy: NetworkPolicy) -> Self {
        Self {
            policy,
            cache: Arc::new(RwLock::new(HashMap::with_capacity(256))),
            preconnect_origins: Arc::new(RwLock::new(Vec::new())),
            bytes_saved: Arc::new(RwLock::new(0)),
        }
    }

    pub fn prepare_url(&self, raw_url: &str, shield: &EmooShield) -> Result<String, NetError> {
        let mut normalized = raw_url.trim().to_owned();
        if normalized.starts_with("http://") && self.policy.enforce_https {
            normalized = normalized.replacen("http://", "https://", 1);
        }
        if !normalized.starts_with("https://") && !normalized.starts_with("http://") {
            return Err(NetError::InvalidUrl(normalized));
        }

        let without_scheme = normalized
            .strip_prefix("https://")
            .or_else(|| normalized.strip_prefix("http://"))
            .unwrap_or(&normalized);
        let authority = without_scheme.split('/').next().unwrap_or("");
        let host = authority.split(':').next().unwrap_or("");
        if host.is_empty() {
            return Err(NetError::InvalidUrl(normalized));
        }
        if is_private_host(host) {
            return Err(NetError::BlockedPrivateHost(host.to_owned()));
        }

        let cleaned = shield.strip_tracking_params(&normalized);
        let verdict = shield.inspect_request(&cleaned, false, false);
        if verdict.blocked {
            return Err(NetError::BlockedByShield(
                verdict.matched_rule.unwrap_or_else(|| "shield-rule".to_owned()),
            ));
        }
        Ok(cleaned)
    }

    /// بناء الترويسات القياسية المتوافقة مع المواقع الحديثة مع احترام توفير الباقة
    pub fn build_request_headers(&self, cached_etag: Option<&str>) -> Vec<(&'static str, String)> {
        let mut headers = vec![
            ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8".to_owned()),
            ("Accept-Encoding", self.policy.accept_encoding.to_owned()),
            ("Accept-Language", "ar,en-US;q=0.9,en;q=0.8".to_owned()),
            ("Upgrade-Insecure-Requests", "1".to_owned()),
        ];
        if self.policy.data_saver {
            headers.push(("Save-Data", "on".to_owned()));
        }
        if let Some(etag) = cached_etag {
            headers.push(("If-None-Match", etag.to_owned()));
        }
        headers
    }

    pub fn should_defer_media(&self, content_type: &str, estimated_bytes: usize) -> bool {
        if !self.policy.data_saver && !self.policy.battery_saver {
            return false;
        }
        (content_type.starts_with("image/") || content_type.starts_with("video/"))
            && estimated_bytes > 48 * 1024
    }

    pub async fn hint_preconnect(&self, origin: String) {
        let mut list = self.preconnect_origins.write().await;
        if !list.contains(&origin) && list.len() < 16 {
            list.push(origin);
        }
    }

    pub async fn put_cached(
        &self,
        url: String,
        body: Bytes,
        content_type: String,
        cache_control: &str,
        etag: Option<String>,
        protocol: HttpProtocol,
    ) {
        if let Some(ttl) = parse_cache_max_age(cache_control) {
            self.cache.write().await.insert(
                url,
                CachedEntry {
                    body,
                    content_type,
                    etag,
                    expires_at: Instant::now() + ttl,
                    protocol,
                },
            );
        }
    }

    pub async fn get_cached(&self, url: &str) -> Option<CachedEntry> {
        self.cache.read().await.get(url).and_then(|entry| {
            if entry.expires_at > Instant::now() {
                Some(entry.clone())
            } else {
                None
            }
        })
    }

    pub async fn record_saved_bytes(&self, amount: u64) {
        *self.bytes_saved.write().await += amount;
    }

    pub async fn total_saved_bytes(&self) -> u64 {
        *self.bytes_saved.read().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use emoo_shield::ShieldLevel;

    #[test]
    fn blocks_ssrf_and_negotiates_http3_and_cache() {
        let client = EmooHttpClient::new(NetworkPolicy::default());
        let shield = EmooShield::with_defaults(ShieldLevel::Standard);

        assert_eq!(
            client.prepare_url("http://127.0.0.1/admin", &shield),
            Err(NetError::BlockedPrivateHost("127.0.0.1".to_owned()))
        );
        assert_eq!(
            client.prepare_url("http://localhost:8080/", &shield),
            Err(NetError::BlockedPrivateHost("localhost".to_owned()))
        );
        assert_eq!(
            negotiate_protocol(&["h2", "h3", "http/1.1"], &client.policy.tls),
            HttpProtocol::Http3Quic
        );
        assert_eq!(parse_cache_max_age("public, max-age=120"), Some(Duration::from_secs(120)));
        assert_eq!(parse_cache_max_age("no-store, max-age=60"), None);
    }
}
