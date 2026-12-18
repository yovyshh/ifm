#![forbid(unsafe_code)]
//! Localhost-only Ollama probe for ifm.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// Default Ollama API endpoint. Only loopback HTTP URLs are accepted.
pub const OLLAMA_TAGS_URL: &str = "http://127.0.0.1:11434/api/tags";

/// Default Ollama generate endpoint (loopback only).
pub const OLLAMA_GENERATE_URL: &str = "http://127.0.0.1:11434/api/generate";

/// Default local model for RTX 5070 12 GB VRAM.
pub const DEFAULT_MODEL: &str = "qwen3.5:9b";

/// Prompt schema version used in cache invalidation.
pub const PROMPT_VERSION: &str = "ifm-tier3-v1";

/// Default timeout for the Ollama probe.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(1500);

/// Default timeout for a single classification request.
pub const GENERATE_TIMEOUT: Duration = Duration::from_secs(30);

/// Canonical categories that Tier 3 AI is allowed to emit.
pub const ALLOWED_CATEGORIES: &[&str] = &[
    "Documents",
    "Photos",
    "Videos",
    "Audio",
    "Archives",
    "Installers",
    "CodeSnippets",
    "Fonts",
    "Datasets",
    "Needs Manual Review",
];

/// Privacy-minimal metadata sent to localhost Ollama (never full paths, file text, or images).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AiClassificationRequest {
    /// Basename of the file.
    pub file_name: String,
    /// Lowercase extension (including leading dot, or empty).
    pub ext: String,
    /// Size in bytes.
    pub size_bytes: u64,
    /// Immediate parent directory name only (never full path).
    pub parent_name: String,
}

/// Validated Tier 3 classification result returned by localhost Ollama.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AiClassificationResult {
    /// Canonical category name from `ALLOWED_CATEGORIES`.
    pub category: String,
    /// Optional subcategory name.
    pub subcategory: Option<String>,
    /// Confidence in `[0.0, 1.0]`.
    pub confidence: f64,
    /// Short human-readable reason.
    pub reason: String,
}

const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;
const REJECTED_URL: &str = "rejected non-loopback URL";

/// Result of probing the local Ollama service.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct OllamaProbe {
    /// URL that was probed.
    pub url: String,
    /// True only when a valid `200` JSON response was received.
    pub reachable: bool,
    /// Model names reported by Ollama.
    pub models: Vec<String>,
    /// Error description when unreachable or rejected.
    pub error: Option<String>,
}

fn failed(url: &str, message: impl Into<String>) -> OllamaProbe {
    OllamaProbe {
        url: url.to_string(),
        reachable: false,
        models: Vec::new(),
        error: Some(message.into()),
    }
}

fn parse_local_url(url: &str) -> Result<(SocketAddr, String), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| REJECTED_URL.to_string())?;
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, format!("/{path}")),
        None => (rest, "/".to_string()),
    };
    let port_str = authority
        .strip_prefix("127.0.0.1:")
        .ok_or_else(|| REJECTED_URL.to_string())?;
    let port: u16 = port_str.parse().map_err(|_| REJECTED_URL.to_string())?;
    if port == 0 || path.contains(['\r', '\n', ' ']) {
        return Err(REJECTED_URL.to_string());
    }
    Ok((SocketAddr::from(([127, 0, 0, 1], port)), path))
}

fn parse_models_body(body: &str) -> Result<Vec<String>, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|err| format!("invalid JSON: {err}"))?;
    let array = value
        .get("models")
        .and_then(|models| models.as_array())
        .ok_or_else(|| "missing models array".to_string())?;
    Ok(array
        .iter()
        .filter_map(|item| {
            item.get("name")
                .and_then(|name| name.as_str())
                .or_else(|| item.get("model").and_then(|model| model.as_str()))
                .map(str::to_string)
        })
        .collect())
}

fn decode_chunked(mut input: &[u8]) -> Result<Vec<u8>, String> {
    let malformed = || "malformed chunked response".to_string();
    let mut out = Vec::new();
    loop {
        let line_end = input
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or_else(malformed)?;
        let line = std::str::from_utf8(&input[..line_end]).map_err(|_| malformed())?;
        let size_text = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|_| malformed())?;
        input = &input[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if input.len() < size + 2 || &input[size..size + 2] != b"\r\n" {
            return Err(malformed());
        }
        out.extend_from_slice(&input[..size]);
        input = &input[size + 2..];
    }
}

/// Probe an Ollama `/api/tags` endpoint.
///
/// Only `http://127.0.0.1:<port><path>` URLs are allowed; all other URLs are
/// rejected before any socket is opened.
pub fn probe_ollama(url: &str, timeout: Duration) -> OllamaProbe {
    let (addr, path) = match parse_local_url(url) {
        Ok(parsed) => parsed,
        Err(message) => return failed(url, message),
    };
    let mut stream = match TcpStream::connect_timeout(&addr, timeout) {
        Ok(stream) => stream,
        Err(err) => return failed(url, format!("connect failed: {err}")),
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        addr.port()
    );
    if let Err(err) = stream.write_all(request.as_bytes()) {
        return failed(url, format!("write failed: {err}"));
    }
    let mut buf = Vec::new();
    let mut limited = stream.take(MAX_RESPONSE_BYTES);
    if let Err(err) = limited.read_to_end(&mut buf) {
        return failed(url, format!("read failed: {err}"));
    }
    let Some(sep) = buf.windows(4).position(|window| window == b"\r\n\r\n") else {
        return failed(url, "malformed HTTP response");
    };
    let head = match String::from_utf8(buf[..sep].to_vec()) {
        Ok(head) => head,
        Err(_) => return failed(url, "response is not UTF-8"),
    };
    let raw_body = &buf[sep + 4..];
    let chunked = head.lines().any(|line| {
        let lower = line.to_ascii_lowercase();
        lower.starts_with("transfer-encoding:") && lower.contains("chunked")
    });
    let body_bytes = if chunked {
        match decode_chunked(raw_body) {
            Ok(decoded) => decoded,
            Err(err) => return failed(url, err),
        }
    } else {
        raw_body.to_vec()
    };
    let body = match String::from_utf8(body_bytes) {
        Ok(body) => body,
        Err(_) => return failed(url, "response is not UTF-8"),
    };
    let status_line = head.lines().next().unwrap_or("");
    let Some(code) = status_line.split_whitespace().nth(1) else {
        return failed(url, "malformed HTTP status line");
    };
    if code != "200" {
        return failed(url, format!("HTTP status {code}"));
    }
    match parse_models_body(&body) {
        Ok(models) => OllamaProbe {
            url: url.to_string(),
            reachable: true,
            models,
            error: None,
        },
        Err(err) => failed(url, err),
    }
}

fn validate_ai_json(raw: &str) -> Result<AiClassificationResult, String> {
    let val: serde_json::Value =
        serde_json::from_str(raw.trim()).map_err(|e| format!("invalid AI JSON: {e}"))?;
    let category = val
        .get("category")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .ok_or_else(|| "missing category".to_string())?;
    if !ALLOWED_CATEGORIES.contains(&category) {
        return Err(format!("disallowed AI category: {category}"));
    }
    let subcategory = val
        .get("subcategory")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 40
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ' ')
        })
        .map(str::to_string);
    let confidence = val
        .get("confidence")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| "missing confidence".to_string())?;
    if !confidence.is_finite() || !(0.0..=1.0).contains(&confidence) {
        return Err(format!("invalid confidence: {confidence}"));
    }
    let reason = val
        .get("reason")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Local AI classification")
        .chars()
        .take(200)
        .collect();
    Ok(AiClassificationResult {
        category: category.to_string(),
        subcategory,
        confidence,
        reason,
    })
}

fn post_ollama_once(
    url: &str,
    payload: &str,
    timeout: Duration,
) -> Result<AiClassificationResult, String> {
    let (addr, path) = parse_local_url(url)?;
    let mut stream =
        TcpStream::connect_timeout(&addr, timeout).map_err(|e| format!("connect failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        addr.port(),
        payload.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("write failed: {e}"))?;
    let mut buf = Vec::new();
    let mut limited = stream.take(MAX_RESPONSE_BYTES);
    limited
        .read_to_end(&mut buf)
        .map_err(|e| format!("read failed: {e}"))?;
    let sep = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "malformed HTTP response".to_string())?;
    let head = String::from_utf8(buf[..sep].to_vec())
        .map_err(|_| "response header is not UTF-8".to_string())?;
    let raw_body = &buf[sep + 4..];
    let chunked = head.lines().any(|line| {
        let lower = line.to_ascii_lowercase();
        lower.starts_with("transfer-encoding:") && lower.contains("chunked")
    });
    let body_bytes = if chunked {
        decode_chunked(raw_body)?
    } else {
        raw_body.to_vec()
    };
    let body =
        String::from_utf8(body_bytes).map_err(|_| "response body is not UTF-8".to_string())?;
    let status_line = head.lines().next().unwrap_or("");
    let code = status_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| "malformed HTTP status line".to_string())?;
    if code != "200" {
        return Err(format!("HTTP status {code}"));
    }
    let outer: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("invalid Ollama envelope JSON: {e}"))?;
    let inner = outer
        .get("response")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "missing response field in Ollama output".to_string())?;
    validate_ai_json(inner)
}

/// Classify a single ambiguous file using localhost-only Ollama (`POST /api/generate`).
///
/// Only `http://127.0.0.1:<port><path>` URLs are accepted. Retries once on transient I/O errors.
pub fn classify_with_ollama(
    url: &str,
    model: &str,
    req: &AiClassificationRequest,
    timeout: Duration,
) -> Result<AiClassificationResult, String> {
    parse_local_url(url)?;
    let prompt = format!(
        "Classify this standalone personal file into ONE category from: Documents, Photos, Videos, Audio, Archives, Installers, CodeSnippets, Fonts, Datasets, Needs Manual Review.\n\
         If uncertain, choose \"Needs Manual Review\".\n\
         File metadata: name=\"{}\", ext=\"{}\", size_bytes={}, parent_folder=\"{}\".\n\
         Respond ONLY with JSON: {{\"category\":\"...\",\"subcategory\":null,\"confidence\":0.0,\"reason\":\"...\"}}",
        req.file_name.replace('"', ""),
        req.ext.replace('"', ""),
        req.size_bytes,
        req.parent_name.replace('"', "")
    );
    let body = serde_json::json!({
        "model": model,
        "prompt": prompt,
        "stream": false,
        "format": "json",
        "options": {
            "temperature": 0.0,
            "num_predict": 160
        }
    })
    .to_string();
    match post_ollama_once(url, &body, timeout) {
        Ok(res) => Ok(res),
        Err(first_err) if first_err.contains("read failed") || first_err.contains("connect") => {
            post_ollama_once(url, &body, timeout)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    fn mock_server(status: &str, body: &str) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });
        (format!("http://127.0.0.1:{port}/api/tags"), handle)
    }

    #[test]
    fn rejects_non_loopback_url() {
        let probe = probe_ollama(
            "http://192.168.1.10:11434/api/tags",
            Duration::from_millis(200),
        );
        assert!(!probe.reachable);
        assert!(probe.models.is_empty());
        assert_eq!(probe.error.as_deref(), Some("rejected non-loopback URL"));
        let https = probe_ollama(
            "https://127.0.0.1:11434/api/tags",
            Duration::from_millis(200),
        );
        assert!(!https.reachable);
        assert_eq!(https.error.as_deref(), Some("rejected non-loopback URL"));
        let localhost = probe_ollama(
            "http://localhost:11434/api/tags",
            Duration::from_millis(200),
        );
        assert!(!localhost.reachable);
        assert_eq!(
            localhost.error.as_deref(),
            Some("rejected non-loopback URL")
        );
    }

    #[test]
    fn parses_names_and_models() {
        let models = parse_models_body(
            r#"{"models":[{"name":"qwen3.5:9b"},{"model":"llama3:8b"},{"name":5}]}"#,
        )
        .unwrap();
        assert_eq!(
            models,
            vec!["qwen3.5:9b".to_string(), "llama3:8b".to_string()]
        );
        assert!(parse_models_body("not json").is_err());
        assert!(parse_models_body("{}").is_err());
    }

    #[test]
    fn probes_valid_ollama_response() {
        let (url, handle) = mock_server(
            "200 OK",
            r#"{"models":[{"name":"qwen3.5:9b"},{"name":"llama3:8b"}]}"#,
        );
        let probe = probe_ollama(&url, Duration::from_secs(2));
        handle.join().unwrap();
        assert!(probe.reachable, "error: {:?}", probe.error);
        assert_eq!(probe.url, url);
        assert_eq!(
            probe.models,
            vec!["qwen3.5:9b".to_string(), "llama3:8b".to_string()]
        );
        assert!(probe.error.is_none());
    }

    #[test]
    fn probes_chunked_ollama_response() {
        let body = r#"{"models":[{"name":"qwen3.5:9b"},{"name":"llama3:8b"}]}"#;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            body.len(),
            body
        );
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });
        let url = format!("http://127.0.0.1:{port}/api/tags");
        let probe = probe_ollama(&url, Duration::from_secs(2));
        handle.join().unwrap();
        assert!(probe.reachable, "error: {:?}", probe.error);
        assert_eq!(
            probe.models,
            vec!["qwen3.5:9b".to_string(), "llama3:8b".to_string()]
        );
        assert!(probe.error.is_none());
    }

    #[test]
    fn reports_invalid_json_body() {
        let (url, handle) = mock_server("200 OK", "not json");
        let probe = probe_ollama(&url, Duration::from_secs(2));
        handle.join().unwrap();
        assert!(!probe.reachable);
        assert!(probe.models.is_empty());
        assert!(probe.error.as_deref().is_some_and(|e| !e.is_empty()));
    }

    #[test]
    fn reports_http_error_status() {
        let (url, handle) = mock_server("500 Internal Server Error", "{}");
        let probe = probe_ollama(&url, Duration::from_secs(2));
        handle.join().unwrap();
        assert!(!probe.reachable);
        assert!(
            probe.error.as_deref().is_some_and(|e| e.contains("500")),
            "unexpected error: {:?}",
            probe.error
        );
    }

    #[test]
    fn unreachable_loopback_port_is_reported() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let url = format!("http://127.0.0.1:{port}/api/tags");
        let probe = probe_ollama(&url, Duration::from_millis(300));
        assert!(!probe.reachable);
        assert!(probe.models.is_empty());
        assert!(probe.error.as_deref().is_some_and(|e| !e.is_empty()));
    }

    #[test]
    fn classify_with_ollama_validates_response_and_rejects_bad_categories() {
        let req = AiClassificationRequest {
            file_name: "notes_backup.dat".into(),
            ext: ".dat".into(),
            size_bytes: 2048,
            parent_name: "Downloads".into(),
        };
        // Non-loopback rejected before socket
        let remote = classify_with_ollama(
            "http://10.0.0.5:11434/api/generate",
            DEFAULT_MODEL,
            &req,
            Duration::from_millis(200),
        );
        assert!(remote.is_err());

        // Valid response
        let inner = r#"{"category":"Documents","subcategory":"Notes","confidence":0.88,"reason":"Looks like exported notes"}"#;
        let envelope = serde_json::json!({ "response": inner }).to_string();
        let (url, handle) = mock_server("200 OK", &envelope);
        let ok = classify_with_ollama(&url, DEFAULT_MODEL, &req, Duration::from_secs(2)).unwrap();
        handle.join().unwrap();
        assert_eq!(ok.category, "Documents");
        assert_eq!(ok.subcategory.as_deref(), Some("Notes"));
        assert!((ok.confidence - 0.88).abs() < 1e-6);

        // Disallowed category rejected
        let bad_inner =
            r#"{"category":"SystemOverride","subcategory":null,"confidence":0.99,"reason":"bad"}"#;
        let bad_env = serde_json::json!({ "response": bad_inner }).to_string();
        let (bad_url, bad_handle) = mock_server("200 OK", &bad_env);
        let bad = classify_with_ollama(&bad_url, DEFAULT_MODEL, &req, Duration::from_secs(2));
        bad_handle.join().unwrap();
        assert!(bad.is_err());
    }
}
