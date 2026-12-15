fn anki_url(url: Option<String>) -> String {
    url.filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| vesta_ankiconnect::DEFAULT_URL.to_string())
}

#[tauri::command]
pub async fn ankiconnect_ping(url: Option<String>) -> Result<u32, String> {
    vesta_ankiconnect::ping(&anki_url(url)).await
}

#[tauri::command]
pub async fn ankiconnect_deck_names(url: Option<String>) -> Result<Vec<String>, String> {
    vesta_ankiconnect::deck_names(&anki_url(url)).await
}

#[tauri::command]
pub async fn ankiconnect_import_package(path: String, url: Option<String>) -> Result<bool, String> {
    vesta_ankiconnect::import_package(&anki_url(url), &path).await?;
    Ok(true)
}

fn sentence_text(html: &str) -> String {
    let spaced = html
        .replace("<br>", " ")
        .replace("<br/>", " ")
        .replace("<br />", " ")
        .replace("</div>", " ")
        .replace("</p>", " ");
    vesta_refine::strip_html(&spaced)
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[tauri::command]
pub async fn ankiconnect_sentence_hashes(
    url: Option<String>,
    expression: String,
) -> Result<std::collections::HashSet<String>, String> {
    let mut hashes = std::collections::HashSet::new();
    vesta_ankiconnect::visit_sentence_fields(&anki_url(url), &expression, |value| {
        let text = sentence_text(value);
        if !text.trim().is_empty() {
            hashes.insert(vesta_flashcards::sentence_hash(&text));
        }
    })
    .await?;
    Ok(hashes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anki_field_html_matches_plain_subtitles() {
        assert_eq!(sentence_text("<b>Rock</b> &amp;<br>roll"), "Rock & roll");
        assert_eq!(sentence_text("3 &lt; 4"), "3 < 4");
    }
}
