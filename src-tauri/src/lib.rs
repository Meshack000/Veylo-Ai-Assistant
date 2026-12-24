fn load_gemini_key() -> Result<String, String> {
  if let Ok(key) = std::env::var("GEMINI_API_KEY") {
    if !key.trim().is_empty() {
      return Ok(key);
    }
  }

  for path in [".env.local", "frontend/.env.local", "../.env.local"] {
    if std::path::Path::new(path).is_file() {
      dotenvy::from_filename(path).map_err(|error| format!("Failed to load {path}: {error}"))?;
      if let Ok(key) = std::env::var("GEMINI_API_KEY") {
        if !key.trim().is_empty() {
          return Ok(key);
        }
      }
    }
  }

  Err("GEMINI_API_KEY is not set".to_string())
}

#[tauri::command]
async fn ask_veylo(prompt: String) -> Result<String, String> {
  let prompt = prompt.trim();
  if prompt.is_empty() {
    return Err("Prompt cannot be empty".to_string());
  }

  let api_key = load_gemini_key()?;
  let response = reqwest::Client::new()
    .post("https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent")
    .header("x-goog-api-key", api_key)
    .json(&serde_json::json!({
      "contents": [{
        "parts": [{ "text": prompt }]
      }]
    }))
    .send()
    .await
    .map_err(|error| format!("Gemini request failed: {error}"))?;

  let status = response.status();
  let body: serde_json::Value = response
    .json()
    .await
    .map_err(|error| format!("Failed to read Gemini response: {error}"))?;

  if !status.is_success() {
    let message = body
      .pointer("/error/message")
      .and_then(serde_json::Value::as_str)
      .unwrap_or("Gemini returned an error");
    return Err(format!("Gemini error ({status}): {message}"));
  }

  body.pointer("/candidates/0/content/parts/0/text")
    .and_then(serde_json::Value::as_str)
    .map(str::to_string)
    .ok_or_else(|| "Gemini returned an unexpected response".to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  tauri::Builder::default()
    .setup(|app| {
      if cfg!(debug_assertions) {
        app.handle().plugin(
          tauri_plugin_log::Builder::default()
            .level(log::LevelFilter::Info)
            .build(),
        )?;
      }
      Ok(())
    })
    .invoke_handler(tauri::generate_handler![ask_veylo])
    .run(tauri::generate_context!())
    .expect("error while building tauri application");
}
