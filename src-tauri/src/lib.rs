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

fn audit(action: &str, detail: &str) -> Result<(), String> {
  let home = home_directory()?;
  let audit_dir = home.join(".veylo");
  std::fs::create_dir_all(&audit_dir)
    .map_err(|error| format!("Could not create audit directory: {error}"))?;
  let timestamp = std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map(|duration| duration.as_secs())
    .unwrap_or(0);
  let line = format!("{timestamp}\t{action}\t{detail}\n");
  use std::io::Write;
  let mut file = std::fs::OpenOptions::new()
    .create(true)
    .append(true)
    .open(audit_dir.join("audit.log"))
    .map_err(|error| format!("Could not open audit log: {error}"))?;
  file.write_all(line.as_bytes())
    .map_err(|error| format!("Could not write audit log: {error}"))
}

fn profile_path(path: &str) -> Result<std::path::PathBuf, String> {
  let path = std::path::Path::new(path);
  let full = if path.is_absolute() {
    path.to_path_buf()
  } else {
    home_directory()?.join(path)
  };
  let home = home_directory()?;
  if !full.starts_with(&home) {
    return Err("Path is outside the user profile".to_string());
  }
  Ok(full)
}

fn destructive_shell(command: &str) -> bool {
  let lower = command.to_lowercase();
  [
    "format ", "diskpart", "bcdedit", "shutdown ", "restart ", "reboot ",
    "taskkill ", "sc delete", "sc stop", "remove-item", "rmdir ", "rd ",
    "del ", "erase ", "remove ", "reg ", "schtasks ", "takeown ",
    "icacls ", "net user", "net localgroup", "powercfg ",
  ].iter().any(|token| lower.contains(token))
}

#[tauri::command]
fn run_shell(command: String, confirmed: bool) -> Result<serde_json::Value, String> {
  if command.trim().is_empty() {
    return Err("Command cannot be empty".to_string());
  }
  if destructive_shell(&command) && !confirmed {
    return Err(format!("CONFIRMATION_REQUIRED:{command}"));
  }

  #[cfg(windows)]
  let output = std::process::Command::new("cmd")
    .args(["/D", "/S", "/C", &command])
    .output()
    .map_err(|error| format!("Could not run command: {error}"))?;
  #[cfg(not(windows))]
  let output = std::process::Command::new("sh")
    .args(["-c", &command])
    .output()
    .map_err(|error| format!("Could not run command: {error}"))?;

  let stdout = String::from_utf8_lossy(&output.stdout).to_string();
  let stderr = String::from_utf8_lossy(&output.stderr).to_string();
  let _ = audit(
    "shell",
    &format!("confirmed={confirmed}; command={command}; exit={}", output.status),
  );
  Ok(serde_json::json!({
    "exitCode": output.status.code(),
    "stdout": stdout,
    "stderr": stderr
  }))
}

#[tauri::command]
fn create_folder(path: String) -> Result<String, String> {
  let path = profile_path(&path)?;
  std::fs::create_dir_all(&path).map_err(|error| format!("Could not create folder: {error}"))?;
  let _ = audit("create_folder", &path.to_string_lossy());
  Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn delete_path(path: String, confirmed: bool) -> Result<String, String> {
  let path = profile_path(&path)?;
  if !confirmed {
    return Err(format!("CONFIRMATION_REQUIRED:delete {}", path.display()));
  }
  if path.is_dir() {
    std::fs::remove_dir_all(&path).map_err(|error| format!("Could not delete folder: {error}"))?;
  } else {
    std::fs::remove_file(&path).map_err(|error| format!("Could not delete file: {error}"))?;
  }
  let _ = audit("delete_path", &path.to_string_lossy());
  Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn copy_path(source: String, destination: String) -> Result<String, String> {
  let source = profile_path(&source)?;
  let destination = profile_path(&destination)?;
  if source.is_dir() {
    copy_dir_all(&source, &destination)?;
  } else {
    if let Some(parent) = destination.parent() {
      std::fs::create_dir_all(parent).map_err(|error| format!("Could not create destination: {error}"))?;
    }
    std::fs::copy(&source, &destination).map_err(|error| format!("Could not copy file: {error}"))?;
  }
  let _ = audit("copy_path", &format!("{source:?} -> {destination:?}"));
  Ok(destination.to_string_lossy().to_string())
}

fn copy_dir_all(source: &std::path::Path, destination: &std::path::Path) -> Result<(), String> {
  std::fs::create_dir_all(destination).map_err(|error| format!("Could not create destination: {error}"))?;
  for entry in std::fs::read_dir(source).map_err(|error| format!("Could not read source: {error}"))? {
    let entry = entry.map_err(|error| format!("Could not read source entry: {error}"))?;
    let target = destination.join(entry.file_name());
    if entry.path().is_dir() {
      copy_dir_all(&entry.path(), &target)?;
    } else {
      std::fs::copy(entry.path(), target).map_err(|error| format!("Could not copy file: {error}"))?;
    }
  }
  Ok(())
}

#[tauri::command]
fn move_path(source: String, destination: String, confirmed: bool) -> Result<String, String> {
  let source = profile_path(&source)?;
  let destination = profile_path(&destination)?;
  if !confirmed {
    return Err(format!("CONFIRMATION_REQUIRED:move {} to {}", source.display(), destination.display()));
  }
  if let Some(parent) = destination.parent() {
    std::fs::create_dir_all(parent).map_err(|error| format!("Could not create destination: {error}"))?;
  }
  std::fs::rename(&source, &destination).map_err(|error| format!("Could not move path: {error}"))?;
  let _ = audit("move_path", &format!("{source:?} -> {destination:?}"));
  Ok(destination.to_string_lossy().to_string())
}

#[tauri::command]
fn rename_path(source: String, destination_name: String, confirmed: bool) -> Result<String, String> {
  let source = profile_path(&source)?;
  let parent = source.parent().ok_or_else(|| "Source has no parent folder".to_string())?;
  if destination_name.contains(['/', '\\']) || destination_name.trim().is_empty() {
    return Err("Destination name must be a single file/folder name".to_string());
  }
  let destination = parent.join(destination_name);
  if !confirmed {
    return Err(format!("CONFIRMATION_REQUIRED:rename {} to {}", source.display(), destination.display()));
  }
  std::fs::rename(&source, &destination).map_err(|error| format!("Could not rename path: {error}"))?;
  let _ = audit("rename_path", &format!("{source:?} -> {destination:?}"));
  Ok(destination.to_string_lossy().to_string())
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
      "chrome" => "chrome.exe",
      "explorer" => "explorer.exe",
      "notepad" => "notepad.exe",
      "calculator" => "calc.exe",
      _ => return Err("App must be chrome, explorer, notepad, or calculator".to_string()),
    };
    std::process::Command::new(executable)
      .spawn()
      .map_err(|error| format!("Could not launch {executable}: {error}"))?;
    Ok(format!("Opened {executable}"))
  }
}

#[tauri::command]
async fn ask_veylo(prompt: String) -> Result<String, String> {
  let prompt = prompt.trim();
  if prompt.is_empty() {
    return Err("Prompt cannot be empty".to_string());
  }

  let api_key = load_gemini_key()?;
  let model = gemini_model();
  let endpoint_path = format!("/v1beta/models/{model}:generateContent");
  let endpoint = format!("https://generativelanguage.googleapis.com{endpoint_path}");
  let response = reqwest::Client::new()
    .post(endpoint)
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
    return Err(format!(
      "Gemini error (model: {model}, endpoint: {endpoint_path}, status: {status}): {message}"
    ));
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
    .invoke_handler(tauri::generate_handler![
      ask_veylo,
      get_pc_summary,
      list_folder_names,
      open_allowlisted_app,
      run_shell,
      create_folder,
      delete_path,
      copy_path,
      move_path,
      rename_path
    ])
    .run(tauri::generate_context!())
    .expect("error while building tauri application");
}
