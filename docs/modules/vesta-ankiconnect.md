# vesta-ankiconnect

Asynchronous HTTP client for direct integration with local Anki instances via the AnkiConnect add-on.

## What it does

`vesta-ankiconnect` communicates with Anki's local JSON-RPC API (`DEFAULT_URL = "http://127.0.0.1:8765"`, `API_VERSION = 6`) to perform direct deck synchronization:
- **Ping & Version Check (`ping`)**: Confirms Anki is running and reachable, returning the supported AnkiConnect API version.
- **Sentence lookup (`visit_sentence_fields`)**: Read-only `findNotes` and `notesInfo` calls in pages of 250 notes. Visits Expression, Sentence and the caller's custom expression field across all decks of the open profile. Unusual field names use a full ID scan to avoid injecting search syntax.
- **Deck Inspection (`deck_names`)**: Fetches existing deck names.
- **Deck Creation (`create_deck`)**: Creates a deck when the caller explicitly invokes `create_deck`.
- **Note Injection (`add_notes`)**: Pushes `AnkiNote` items into Anki and returns `Vec<Option<i64>>` (where `None` indicates a skipped duplicate).
- **Package and Media Helpers (`import_package`, `store_media_file`)**: Imports an `.apkg` archive or stores base64-encoded media files.
- **Shared Connection Pool**: Uses a persistent `reqwest::Client` with a shared HTTP connection pool.

## Crate Info

- **Path**: `lib/vesta-ankiconnect`
- **Dependencies**: `reqwest`, `serde`, `serde_json`

## Rust API Example

```toml
[dependencies]
vesta-ankiconnect = { git = "https://github.com/vesta-learning/vesta" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use std::collections::HashMap;
use vesta_ankiconnect::{DEFAULT_URL, add_notes, create_deck, deck_names, ping, AnkiNote};

#[tokio::main]
async fn main() -> Result<(), String> {
    // Verify AnkiConnect is active
    let version = ping(DEFAULT_URL).await?;
    println!("AnkiConnect version: {version}");
    let decks = deck_names(DEFAULT_URL).await?;
    println!("Available decks: {decks:?}");

    // Create the target deck explicitly; the Basic model must also exist.
    create_deck(DEFAULT_URL, "Japanese Immersion").await?;
    let mut fields = HashMap::new();
    fields.insert("Front".to_string(), "こんにちは".to_string());
    fields.insert("Back".to_string(), "Hello".to_string());

    let note = AnkiNote {
        deck_name: "Japanese Immersion".to_string(),
        model_name: "Basic".to_string(),
        fields,
        tags: vec!["JLPT::N5".to_string(), "Vesta".to_string()],
    };

    add_notes(DEFAULT_URL, &[note]).await?;
    Ok(())
}
```

`add_notes` does not create the deck or model. Ensure the note model exists in
Anki before adding notes.
