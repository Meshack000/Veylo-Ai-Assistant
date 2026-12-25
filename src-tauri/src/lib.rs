fn load_project_env() {
  for path in [".env.local", "frontend/.env.local", "../.env.local"] {
    if std::path::Path::new(path).is_file() {
      let _ = dotenvy::from_filename(path);
    }
  }
}

fn load_gemini_key() -> Result<String, String> {
  load_project_env();
  if let Ok(key) = std::env::var("GEMINI_API_KEY") {
    if !key.trim().is_empty() {
      return Ok(key);
    }
  }
  Err("GEMINI_API_KEY is not set".to_string())
}

fn gemini_model() -> String {
  std::env::var("GEMINI_MODEL")
    .ok()
    .map(|model| model.trim().trim_start_matches("models/").to_string())
    .filter(|model| !model.is_empty())
    .unwrap_or_else(|| "gemini-3.5-flash-lite".to_string())
}

fn home_directory() -> Result<std::path::PathBuf, String> {
  if let Ok(profile) = std::env::var("USERPROFILE") {
    if !profile.trim().is_empty() {
      return Ok(std::path::PathBuf::from(profile));
    }
  }
  if let (Ok(drive), Ok(path)) = (std::env::var("HOMEDRIVE"), std::env::var("HOMEPATH")) {
    let profile = format!("{drive}{path}");
    if !profile.trim().is_empty() {
      return Ok(std::path::PathBuf::from(profile));
    }
  }
  Err("Could not determine the user's home directory".to_string())
}

#[tauri::command]
fn get_pc_time() -> Result<String, String> {
  Ok(chrono::Local::now().format("%A, %B %-d, %Y at %-I:%M:%S %p").to_string())
}

#[tauri::command]
fn create_desktop_folder(name: String) -> Result<String, String> {
  let name = name.trim();
  if name.is_empty()
    || matches!(name, "." | "..")
    || name.contains(['/', '\\'])
    || name.len() >= 2 && name.as_bytes()[1] == b':'
  {
    return Err("Invalid folder name".to_string());
  }

  let desktop = std::env::var("USERPROFILE")
    .ok()
    .map(std::path::PathBuf::from)
    .map(|home| home.join("Desktop"))
    .ok_or_else(|| "Could not resolve Desktop directory".to_string())?;
  let path = desktop.join(name);
  std::fs::create_dir_all(&path)
    .map_err(|error| format!("Could not create desktop folder: {error}"))?;
  Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn get_pc_summary() -> Result<serde_json::Value, String> {
  let home = home_directory()?;
  let username = std::env::var("USERNAME")
    .ok()
    .filter(|value| !value.trim().is_empty())
    .or_else(|| std::env::var("USER").ok())
    .filter(|value| !value.trim().is_empty());
  let hostname = std::env::var("COMPUTERNAME")
    .ok()
    .filter(|value| !value.trim().is_empty())
    .or_else(|| std::env::var("HOSTNAME").ok())
    .filter(|value| !value.trim().is_empty());

  Ok(serde_json::json!({
    "os": std::env::consts::OS,
    "arch": std::env::consts::ARCH,
    "hostname": hostname,
    "username": username,
    "home": home,
    "desktop": home.join("Desktop"),
    "documents": home.join("Documents")
  }))
}

#[tauri::command]
fn list_folder_names(folder: String) -> Result<Vec<String>, String> {
  let folder_key = folder.trim().to_lowercase();
  if folder_key.contains("..") {
    return Err("Folder must be desktop, downloads, or documents".to_string());
  }
  if !matches!(folder_key.as_str(), "desktop" | "downloads" | "documents") {
    return Err("Folder must be desktop, downloads, or documents".to_string());
  }

  let folder_name = if folder_key == "desktop" {
    "Desktop"
  } else if folder_key == "downloads" {
    "Downloads"
  } else {
    "Documents"
  };
  let path = home_directory()?.join(folder_name);
  let entries = std::fs::read_dir(&path)
    .map_err(|error| format!("Could not read {}: {error}", path.display()))?;

  let mut names = Vec::new();
  for entry in entries.flatten() {
    if names.len() >= 50 {
      break;
    }
    if let Some(name) = entry.file_name().to_str() {
      names.push(name.to_string());
    }
  }
  names.sort_by_key(|name| name.to_lowercase());
  Ok(names)
}

#[tauri::command]
fn open_allowlisted_app(app: String) -> Result<String, String> {
  #[cfg(not(windows))]
  {
    let _ = app;
    return Err("Allowlisted app launching is currently supported only on Windows".to_string());
  }

  #[cfg(windows)]
  {
    let executable = match app.trim().to_lowercase().as_str() {
      "chrome" => {
        let candidates = [
          std::env::var("LOCALAPPDATA")
            .ok()
            .map(|root| std::path::PathBuf::from(root).join(r"Google\Chrome\Application\chrome.exe")),
          std::env::var("ProgramFiles")
            .ok()
            .map(|root| std::path::PathBuf::from(root).join(r"Google\Chrome\Application\chrome.exe")),
          std::env::var("ProgramFiles(x86)")
            .ok()
            .map(|root| std::path::PathBuf::from(root).join(r"Google\Chrome\Application\chrome.exe")),
        ];
        candidates
          .into_iter()
          .flatten()
          .find(|path| path.is_file())
          .ok_or_else(|| "Chrome was not found in its standard Windows locations".to_string())?
      }
      "explorer" => system_root_path("explorer.exe")?,
      "notepad" => system_root_path(r"System32\notepad.exe")?,
      "calculator" => system_root_path(r"System32\calc.exe")?,
      _ => return Err("App must be chrome, explorer, notepad, or calculator".to_string()),
    };
    std::process::Command::new(executable)
      .spawn()
      .map_err(|error| format!("Could not launch app: {error}"))?;
    Ok(format!("Opened {}", app.trim().to_lowercase()))
  }
}

#[cfg(windows)]
fn system_root_path(relative: &str) -> Result<std::path::PathBuf, String> {
  let root = std::env::var("SystemRoot").map_err(|_| "SystemRoot is unavailable".to_string())?;
  let path = std::path::PathBuf::from(root).join(relative);
  if path.is_file() {
    Ok(path)
  } else {
    Err(format!("Could not find {} in SystemRoot", relative))
  }
}

#[cfg(windows)]
fn normalize_app_name(name: &str) -> String {
  name.trim()
    .to_lowercase()
    .replace(".exe", "")
    .replace(['-', '_'], " ")
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
}

#[cfg(windows)]
fn app_matches(candidate: &str, query: &str) -> bool {
  let candidate = normalize_app_name(candidate);
  let query = normalize_app_name(query);
  candidate == query || candidate.starts_with(&query) || candidate.contains(&query)
}

#[cfg(windows)]
fn shortcut_directories() -> Vec<std::path::PathBuf> {
  let mut directories = Vec::new();
  if let Ok(appdata) = std::env::var("APPDATA") {
    directories.push(std::path::PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu"));
  }
  if let Ok(programdata) = std::env::var("ProgramData") {
    directories.push(std::path::PathBuf::from(programdata).join(r"Microsoft\Windows\Start Menu"));
  }
  if let Ok(profile) = std::env::var("USERPROFILE") {
    let profile = std::path::PathBuf::from(profile);
    directories.push(profile.join("Desktop"));
  }
  if let Ok(public) = std::env::var("PUBLIC") {
    directories.push(std::path::PathBuf::from(public).join("Desktop"));
  }
  directories
}

#[cfg(windows)]
fn find_shortcut(query: &str) -> Option<std::path::PathBuf> {
  for root in shortcut_directories() {
    let mut pending = vec![root];
    let mut visited = 0;
    while let Some(directory) = pending.pop() {
      let Ok(entries) = std::fs::read_dir(directory) else {
        continue;
      };
      for entry in entries.flatten() {
        if visited >= 3000 {
          return None;
        }
        let path = entry.path();
        if path.is_dir() {
          pending.push(path);
        } else if matches!(
          path.extension().and_then(|value| value.to_str()).map(str::to_lowercase).as_deref(),
          Some("lnk") | Some("url")
        ) {
          visited += 1;
          let stem = path.file_stem().and_then(|value| value.to_str()).unwrap_or("");
          if app_matches(stem, query) {
            return Some(path);
          }
        }
      }
    }
  }
  None
}

#[cfg(windows)]
fn registered_app_path(query: &str) -> Option<std::path::PathBuf> {
  use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
  use winreg::HKEY;

  let roots: [HKEY; 2] = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE];
  for root in roots {
    let Ok(key) = winreg::RegKey::predef(root)
      .open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths")
    else {
      continue;
    };
    for name in key.enum_keys().flatten() {
      let Ok(subkey) = key.open_subkey(&name) else {
        continue;
      };
      let command: String = subkey.get_value("").unwrap_or_default();
      if app_matches(&name, query) {
        let executable = command.trim().trim_matches('"');
        let lowercase = executable.to_lowercase();
        let executable = lowercase
          .find(".exe")
          .map(|end| executable[..end + 4].trim_start_matches('"'))
          .unwrap_or(executable)
          .trim_start_matches('"');
        let path = std::path::PathBuf::from(executable);
        if path.is_file() {
          return Some(path);
        }
      }
    }
  }
  None
}

#[tauri::command]
fn open_app(app: String) -> Result<String, String> {
  #[cfg(not(windows))]
  {
    let _ = app;
    return Err("App launching is currently supported only on Windows".to_string());
  }

  #[cfg(windows)]
  {
    let query = app.trim();
    if query.is_empty() || query.contains(['\\', '/']) || query.contains("..") {
      return Err("App name must be provided without a path".to_string());
    }

    if let Some(shortcut) = find_shortcut(query) {
      let shell = system_root_path("explorer.exe")?;
      std::process::Command::new(shell)
        .arg(shortcut)
        .spawn()
        .map_err(|error| format!("Could not open app shortcut: {error}"))?;
      return Ok(format!("Opened {}", query));
    }

    if let Some(executable) = registered_app_path(query) {
      std::process::Command::new(executable)
        .spawn()
        .map_err(|error| format!("Could not launch registered app: {error}"))?;
      return Ok(format!("Opened {}", query));
    }

    Err(format!("No registered app or Start Menu shortcut matched '{query}'"))
  }
}

fn gemini_text(body: &serde_json::Value) -> Option<String> {
  body.pointer("/candidates/0/content/parts/0/text")
    .and_then(serde_json::Value::as_str)
    .map(str::to_string)
}

async fn gemini_request(prompt: &str) -> Result<String, String> {
  let api_key = load_gemini_key()?;
  let model = gemini_model();
  let endpoint_path = format!("/v1beta/models/{model}:generateContent");
  let endpoint = format!("https://generativelanguage.googleapis.com{endpoint_path}");
  let response = reqwest::Client::new()
    .post(endpoint)
    .header("x-goog-api-key", api_key)
    .json(&serde_json::json!({
      "contents": [{ "parts": [{ "text": prompt }] }]
    }))
    .send()
    .await
    .map_err(|error| format!("Gemini request failed: {error}"))?;

  let status = response.status();
  let body = response
    .json::<serde_json::Value>()
    .await
    .map_err(|error| format!("Failed to read Gemini response: {error}"))?;
  if !status.is_success() {
    let message = body.pointer("/error/message")
      .and_then(serde_json::Value::as_str)
      .unwrap_or("Gemini returned an error");
    return Err(format!(
      "Gemini error (model: {model}, endpoint: {endpoint_path}, status: {status}): {message}"
    ));
  }
  gemini_text(&body).ok_or_else(|| "Gemini returned an unexpected response".to_string())
}

fn parse_json_object(text: &str) -> Option<serde_json::Value> {
  let trimmed = text.trim();
  let trimmed = trimmed.strip_prefix("```json").or_else(|| trimmed.strip_prefix("```")).unwrap_or(trimmed);
  let trimmed = trimmed.strip_suffix("```").unwrap_or(trimmed).trim();
  serde_json::from_str(trimmed).ok()
}

fn execute_local_tool(tool: &str, args: &serde_json::Value) -> Result<serde_json::Value, String> {
  match tool {
    "get_pc_time" => Ok(serde_json::json!(get_pc_time()?)),
    "create_desktop_folder" => {
      let name = args.get("name").and_then(serde_json::Value::as_str).unwrap_or("");
      Ok(serde_json::json!(create_desktop_folder(name.to_string())?))
    }
    "get_pc_summary" => get_pc_summary(),
    "list_folder_names" => {
      let folder = args.get("folder").and_then(serde_json::Value::as_str).unwrap_or("downloads");
      Ok(serde_json::json!(list_folder_names(folder.to_string())?))
    }
    "open_allowlisted_app" => {
      let app = args.get("app").and_then(serde_json::Value::as_str).unwrap_or("");
      Ok(serde_json::json!(open_allowlisted_app(app.to_string())?))
    }
    _ => Err(format!("Tool '{tool}' is not allowed")),
  }
}

#[tauri::command]
async fn ask_veylo(prompt: String) -> Result<serde_json::Value, String> {
  let prompt = prompt.trim();
  if prompt.is_empty() {
    return Err("Prompt cannot be empty".to_string());
  }

  let tool_prompt = format!(
    "You control Veylo and may use exactly these local tools: get_pc_time(args {{}}), create_desktop_folder(args {{name}}), get_pc_summary(args {{}}), list_folder_names(args {{folder}}), open_allowlisted_app(args {{app}}). If a tool is needed, respond ONLY with JSON {{\"tool\":\"tool_name\",\"args\":{{...}}}}. Otherwise respond ONLY with JSON {{\"reply\":\"...\"}}. Never claim an action occurred unless a tool was executed. User request: {prompt}"
  );
  let first = gemini_request(&tool_prompt).await?;
  let parsed = parse_json_object(&first)
    .ok_or_else(|| "Gemini did not return the required JSON tool format".to_string())?;

  if let Some(reply) = parsed.get("reply").and_then(serde_json::Value::as_str) {
    return Ok(serde_json::json!({"reply": reply, "tool_used": null, "result": null}));
  }

  let tool = parsed.get("tool").and_then(serde_json::Value::as_str)
    .ok_or_else(|| "Gemini tool response has no tool name".to_string())?;
  let args = parsed.get("args").cloned().unwrap_or(serde_json::json!({}));
  let result = execute_local_tool(tool, &args)?;

  let follow_up = format!(
    "A local tool was executed successfully. Tool: {tool}. Arguments: {args}. Result: {result}. Return ONLY JSON {{\"reply\":\"concise spoken reply\"}}. User request: {prompt}"
  );
  let second = gemini_request(&follow_up).await?;
  let reply = parse_json_object(&second)
    .and_then(|value| value.get("reply").and_then(serde_json::Value::as_str).map(str::to_string))
    .unwrap_or_else(|| "The local action completed.".to_string());

  Ok(serde_json::json!({"reply": reply, "tool_used": tool, "result": result}))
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
    .invoke_handler(tauri::generate_handler![
      ask_veylo,
      get_pc_summary,
      list_folder_names,
      open_allowlisted_app,
      open_app,
      get_pc_time,
      create_desktop_folder
    ])
    .run(tauri::generate_context!())
    .expect("error while building tauri application");
}
