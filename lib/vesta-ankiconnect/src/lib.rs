#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

//! Minimal AnkiConnect HTTP client for pinging Anki, managing decks, importing
//! `.apkg` packages, and pushing notes and media to a running Anki instance.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;
use std::time::Duration;

pub const DEFAULT_URL: &str = "http://127.0.0.1:8765";

pub const API_VERSION: u32 = 6;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
const LONG_TIMEOUT: Duration = Duration::from_secs(120);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Shared loopback HTTP client bypassing system proxies for localhost AnkiConnect calls.
static NO_PROXY_HTTP_CLIENT: LazyLock<Result<reqwest::Client, String>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map_err(|e| e.to_string())
});

/// Shared standard HTTP client for non-loopback AnkiConnect endpoints.
static STANDARD_HTTP_CLIENT: LazyLock<Result<reqwest::Client, String>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map_err(|e| e.to_string())
});

fn is_loopback_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let ip_str = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    ip_str
        .parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

fn client_for_url(url: &str) -> Result<&'static reqwest::Client, String> {
    let client_result = if is_loopback_url(url) {
        &*NO_PROXY_HTTP_CLIENT
    } else {
        &*STANDARD_HTTP_CLIENT
    };
    client_result
        .as_ref()
        .map_err(|e| format!("Failed to initialize AnkiConnect HTTP client: {e}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnkiNote {
    pub deck_name: String,

    pub model_name: String,

    pub fields: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Serialize)]
struct AnkiRequest<'a, P> {
    action: &'a str,
    version: u32,
    params: P,
}

#[derive(Serialize)]
struct EmptyParams {}

#[derive(Serialize)]
struct ImportPackageParams<'a> {
    path: &'a str,
}

#[derive(Serialize)]
struct CreateDeckParams<'a> {
    deck: &'a str,
}

#[derive(Serialize)]
struct AddNoteOptions {
    #[serde(rename = "allowDuplicate")]
    allow_duplicate: bool,
}

#[derive(Serialize)]
struct AddNotePayload<'a> {
    #[serde(rename = "deckName")]
    deck_name: &'a str,
    #[serde(rename = "modelName")]
    model_name: &'a str,
    fields: &'a std::collections::HashMap<String, String>,
    tags: &'a [String],
    options: AddNoteOptions,
}

#[derive(Serialize)]
struct AddNotesParams<'a> {
    notes: Vec<AddNotePayload<'a>>,
}

#[derive(Serialize)]
struct StoreMediaFileParams<'a> {
    filename: &'a str,
    data: &'a str,
}

async fn invoke<P: Serialize>(url: &str, action: &str, params: P) -> Result<Value, String> {
    invoke_with_timeout_and_limit(url, action, params, DEFAULT_TIMEOUT, MAX_RESPONSE_BYTES).await
}

async fn invoke_with_timeout<P: Serialize>(
    url: &str,
    action: &str,
    params: P,
    timeout: Duration,
) -> Result<Value, String> {
    invoke_with_timeout_and_limit(url, action, params, timeout, MAX_RESPONSE_BYTES).await
}

async fn invoke_with_timeout_and_limit<P: Serialize>(
    url: &str,
    action: &str,
    params: P,
    timeout: Duration,
    max_response_bytes: usize,
) -> Result<Value, String> {
    let body = AnkiRequest {
        action,
        version: API_VERSION,
        params,
    };

    let client = client_for_url(url)?;
    let mut response = client
        .post(url)
        .json(&body)
        .timeout(timeout)
        .send()
        .await
        .map_err(|e| {
            format!("AnkiConnect is unreachable at {url}: {e}. Is Anki running with the AnkiConnect add-on installed?")
        })?;

    let status = response.status();
    if let Some(content_length) = response.content_length()
        && content_length > max_response_bytes as u64
    {
        return Err(format!(
            "AnkiConnect response exceeds maximum allowed size ({content_length} > {max_response_bytes} bytes)"
        ));
    }

    let mut body_bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("Invalid AnkiConnect response: {e}"))?
    {
        if body_bytes.len().saturating_add(chunk.len()) > max_response_bytes {
            return Err(format!(
                "AnkiConnect response exceeds maximum allowed size ({max_response_bytes} bytes)"
            ));
        }
        body_bytes.extend_from_slice(&chunk);
    }

    if !status.is_success() {
        let text = String::from_utf8_lossy(&body_bytes);
        let preview: String = text.trim().chars().take(300).collect();
        return Err(if preview.is_empty() {
            format!("AnkiConnect HTTP error ({status})")
        } else {
            format!("AnkiConnect HTTP error ({status}): {preview}")
        });
    }

    let mut payload: Value = serde_json::from_slice(&body_bytes)
        .map_err(|e| format!("Invalid AnkiConnect response: {e}"))?;

    if let Some(err) = payload.get("error").filter(|e| !e.is_null()) {
        let message = err
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| err.to_string());
        return Err(format!("AnkiConnect: {message}"));
    }
    payload
        .get_mut("result")
        .map(Value::take)
        .ok_or_else(|| "AnkiConnect response missing result field".to_string())
}

pub async fn ping(url: &str) -> Result<u32, String> {
    let result = invoke(url, "version", EmptyParams {}).await?;
    result
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| "Invalid AnkiConnect version".to_string())
}

pub async fn deck_names(url: &str) -> Result<Vec<String>, String> {
    let result = invoke(url, "deckNames", EmptyParams {}).await?;
    serde_json::from_value(result).map_err(|e| format!("deckNames: {e}"))
}

/// Read selected fields from the open profile, discarding each page after processing.
pub async fn visit_sentence_fields(
    url: &str,
    expression: &str,
    mut visit: impl FnMut(&str) + Send,
) -> Result<(), String> {
    let expression = expression.trim();
    // Only use simple field names in Anki's search grammar. For more unusual
    // names, read all IDs and compare literal field names locally.
    let mut query = String::new();
    if expression
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
    {
        query = r#""Expression:_*" or "Sentence:_*""#.to_string();
        if !expression.is_empty()
            && !["Expression", "Sentence"]
                .iter()
                .any(|key| key.eq_ignore_ascii_case(expression))
        {
            query.push_str(&format!(r#" or "{expression}:_*""#));
        }
    }
    let ids: Vec<i64> = serde_json::from_value(
        invoke(url, "findNotes", serde_json::json!({"query": query})).await?,
    )
    .map_err(|e| format!("findNotes: {e}"))?;
    for page in ids.chunks(250) {
        let notes = invoke(url, "notesInfo", serde_json::json!({"notes": page})).await?;
        visit_sentence_page(&notes, page.len(), expression, &mut visit)?;
    }
    Ok(())
}

fn visit_sentence_page(
    notes: &Value,
    expected: usize,
    expression: &str,
    visit: &mut impl FnMut(&str),
) -> Result<(), String> {
    let rows = notes
        .as_array()
        .filter(|rows| rows.len() == expected)
        .ok_or("Incomplete notesInfo response")?;
    for row in rows {
        let fields = row
            .get("fields")
            .and_then(Value::as_object)
            .ok_or("Missing note fields")?;
        for (name, field) in fields {
            if [expression, "Expression", "Sentence"]
                .iter()
                .any(|key| !key.is_empty() && key.eq_ignore_ascii_case(name))
            {
                let text = field
                    .get("value")
                    .and_then(Value::as_str)
                    .ok_or("Missing field value")?;
                if !text.trim().is_empty() {
                    visit(text);
                }
            }
        }
    }
    Ok(())
}

pub async fn import_package(url: &str, apkg_path: &str) -> Result<(), String> {
    let result = invoke_with_timeout(
        url,
        "importPackage",
        ImportPackageParams { path: apkg_path },
        LONG_TIMEOUT,
    )
    .await?;
    match result.as_bool() {
        Some(true) => Ok(()),
        _ => Err("Import failed: Anki rejected the package".to_string()),
    }
}

pub async fn create_deck(url: &str, name: &str) -> Result<(), String> {
    invoke(url, "createDeck", CreateDeckParams { deck: name }).await?;
    Ok(())
}

pub async fn add_notes(url: &str, notes: &[AnkiNote]) -> Result<Vec<Option<i64>>, String> {
    let payload: Vec<AddNotePayload<'_>> = notes
        .iter()
        .map(|n| AddNotePayload {
            deck_name: &n.deck_name,
            model_name: &n.model_name,
            fields: &n.fields,
            tags: &n.tags,
            options: AddNoteOptions {
                allow_duplicate: false,
            },
        })
        .collect();

    let result = invoke_with_timeout(
        url,
        "addNotes",
        AddNotesParams { notes: payload },
        LONG_TIMEOUT,
    )
    .await?;
    serde_json::from_value(result).map_err(|e| format!("addNotes: {e}"))
}

pub async fn store_media_file(url: &str, filename: &str, data_base64: &str) -> Result<(), String> {
    invoke_with_timeout(
        url,
        "storeMediaFile",
        StoreMediaFileParams {
            filename,
            data: data_base64,
        },
        LONG_TIMEOUT,
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_anki_note_serialization() {
        let mut fields = std::collections::HashMap::new();
        fields.insert("Expression".to_string(), "Hello".to_string());
        fields.insert("Meaning".to_string(), "Ciao".to_string());

        let note = AnkiNote {
            deck_name: "Test Deck".to_string(),
            model_name: "Basic".to_string(),
            fields,
            tags: vec!["vesta".to_string(), "chapter1".to_string()],
        };

        let json = serde_json::to_string(&note).unwrap();
        assert!(json.contains("Test Deck"));
        assert!(json.contains("Hello"));
        assert!(json.contains("vesta"));

        let deserialized: AnkiNote = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.deck_name, "Test Deck");
        assert_eq!(deserialized.tags.len(), 2);
    }

    #[test]
    fn test_add_notes_result_deserialization_with_null_duplicates() {
        // AnkiConnect returns null for duplicates when allowDuplicate is false
        let mock_result = json!([17000000001i64, null, 17000000002i64]);
        let parsed: Vec<Option<i64>> = serde_json::from_value(mock_result).unwrap();

        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0], Some(17000000001i64));
        assert_eq!(parsed[1], None);
        assert_eq!(parsed[2], Some(17000000002i64));
    }

    #[test]
    fn loopback_url_detection_covers_ipv4_ipv6_and_localhost() {
        assert!(is_loopback_url("http://127.0.0.1:8765"));
        assert!(is_loopback_url("http://localhost:8765"));
        assert!(is_loopback_url("http://LOCALHOST:8765/api"));
        assert!(is_loopback_url("http://[::1]:8765"));
        assert!(!is_loopback_url("https://anki.example.com:8765"));
        assert!(!is_loopback_url("not a url"));
    }
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn spawn_server(status: u16, body: &str) -> (String, tokio::task::JoinHandle<Value>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let response = format!(
            "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let handle = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let header_end = loop {
                let n = stream.read(&mut chunk).await.unwrap();
                assert!(n > 0, "unexpected EOF before HTTP headers");
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let headers = std::str::from_utf8(&buf[..header_end]).unwrap();
            let content_length: usize = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse().unwrap())
                })
                .unwrap_or(0);
            while buf.len() < header_end + content_length {
                let n = stream.read(&mut chunk).await.unwrap();
                assert!(n > 0, "unexpected EOF before HTTP body");
                buf.extend_from_slice(&chunk[..n]);
            }
            let req_json: Value =
                serde_json::from_slice(&buf[header_end..header_end + content_length]).unwrap();
            stream.write_all(response.as_bytes()).await.unwrap();
            req_json
        });
        (url, handle)
    }

    #[test]
    fn sentence_pages_ignore_translations_and_reject_partial_data() {
        let page = json!([{"fields":{
            "Sentence":{"value":"Hello"},
            "Meaning":{"value":"Excluded"},
            "expression":{"value":"World"},
            "Target text":{"value":"Custom"}
        }}]);
        let mut fields = Vec::new();
        visit_sentence_page(&page, 1, "Target text", &mut |text| {
            fields.push(text.to_string())
        })
        .unwrap();
        fields.sort();
        assert_eq!(fields, ["Custom", "Hello", "World"]);
        assert!(visit_sentence_page(&page, 2, "Target text", &mut |_| {}).is_err());
        assert!(visit_sentence_page(&json!([{}]), 1, "Target text", &mut |_| {}).is_err());
    }

    #[tokio::test]
    async fn sentence_scan_requests_only_relevant_fields_and_handles_empty_profiles() {
        let (url, request) = spawn_server(200, r#"{"result":[],"error":null}"#).await;
        visit_sentence_fields(&url, "Target text", |_| panic!("Unexpected field"))
            .await
            .unwrap();
        let body = request.await.unwrap();
        assert_eq!(body["action"], "findNotes");
        assert_eq!(
            body["params"]["query"],
            r#""Expression:_*" or "Sentence:_*" or "Target text:_*""#
        );
    }

    #[tokio::test]
    async fn http_errors_missing_results_and_overflow_are_rejected() {
        for (status, body, expected_msg) in [
            (503, r#"{"result":6,"error":null}"#, "HTTP error"),
            (200, r#"{"error":null}"#, "missing result"),
            (
                200,
                r#"{"result":4294967296,"error":null}"#,
                "Invalid AnkiConnect version",
            ),
            (
                200,
                r#"{"result":6,"error":"failure"}"#,
                "AnkiConnect: failure",
            ),
        ] {
            let (url, server) = spawn_server(status, body).await;
            let err = ping(&url).await.unwrap_err();
            let req = server.await.unwrap();
            assert_eq!(
                req,
                json!({ "action": "version", "version": 6, "params": {} })
            );
            assert!(err.contains(expected_msg), "{err}");
            if body.contains("\"failure\"") {
                assert_eq!(err, "AnkiConnect: failure");
            }
        }

        let (url, server) = spawn_server(500, "database locked").await;
        let err = ping(&url).await.unwrap_err();
        server.await.unwrap();
        assert!(err.contains("database locked"), "{err}");

        let (url, server) = spawn_server(200, r#"{"result":false,"error":null}"#).await;
        let err = import_package(&url, "/tmp/a.apkg").await.unwrap_err();
        let req = server.await.unwrap();
        assert_eq!(
            req,
            json!({
                "action": "importPackage",
                "version": 6,
                "params": { "path": "/tmp/a.apkg" }
            })
        );
        assert!(err.contains("rejected"), "{err}");
    }

    #[tokio::test]
    async fn endpoints_send_exact_json_payloads_and_parse_responses() {
        let (url, server) = spawn_server(200, r#"{"result":6,"error":null}"#).await;
        assert_eq!(ping(&url).await.unwrap(), 6);
        assert_eq!(
            server.await.unwrap(),
            json!({ "action": "version", "version": 6, "params": {} })
        );

        let (url, server) = spawn_server(200, r#"{"result":null,"error":null}"#).await;
        create_deck(&url, "Japanese").await.unwrap();
        assert_eq!(
            server.await.unwrap(),
            json!({
                "action": "createDeck",
                "version": 6,
                "params": { "deck": "Japanese" }
            })
        );

        let (url, server) =
            spawn_server(200, r#"{"result":["Default","Vesta"],"error":null}"#).await;
        assert_eq!(
            deck_names(&url).await.unwrap(),
            vec!["Default".to_string(), "Vesta".to_string()]
        );
        assert_eq!(
            server.await.unwrap(),
            json!({ "action": "deckNames", "version": 6, "params": {} })
        );

        let (url, server) = spawn_server(200, r#"{"result":true,"error":null}"#).await;
        import_package(&url, "/tmp/a.apkg").await.unwrap();
        assert_eq!(
            server.await.unwrap(),
            json!({
                "action": "importPackage",
                "version": 6,
                "params": { "path": "/tmp/a.apkg" }
            })
        );

        let (url, server) = spawn_server(200, r#"{"result":"clip.mp3","error":null}"#).await;
        store_media_file(&url, "clip.mp3", "AAAA").await.unwrap();
        assert_eq!(
            server.await.unwrap(),
            json!({
                "action": "storeMediaFile",
                "version": 6,
                "params": { "filename": "clip.mp3", "data": "AAAA" }
            })
        );

        let mut fields = std::collections::HashMap::new();
        fields.insert("Front".to_string(), "猫".to_string());
        fields.insert("Back".to_string(), "cat".to_string());
        let note = AnkiNote {
            deck_name: "Japanese".to_string(),
            model_name: "Basic".to_string(),
            fields,
            tags: vec!["vesta".to_string()],
        };
        let (url, server) = spawn_server(200, r#"{"result":[101,null],"error":null}"#).await;
        let added = add_notes(&url, &[note]).await.unwrap();
        assert_eq!(added, vec![Some(101), None]);
        assert_eq!(
            server.await.unwrap(),
            json!({
                "action": "addNotes",
                "version": 6,
                "params": {
                    "notes": [{
                        "deckName": "Japanese",
                        "modelName": "Basic",
                        "fields": { "Front": "猫", "Back": "cat" },
                        "tags": ["vesta"],
                        "options": { "allowDuplicate": false }
                    }]
                }
            })
        );
    }

    #[tokio::test]
    async fn oversized_response_is_rejected() {
        let (url, server) =
            spawn_server(200, r#"{"result":"0123456789abcdef","error":null}"#).await;
        let err =
            invoke_with_timeout_and_limit(&url, "version", EmptyParams {}, DEFAULT_TIMEOUT, 8)
                .await
                .unwrap_err();
        server.await.unwrap();
        assert!(err.contains("exceeds maximum allowed size"), "{err}");
    }
}
