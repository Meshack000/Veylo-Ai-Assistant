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

fn history_file() -> Result<std::path::PathBuf, String> {
  let app_data = std::env::var("APPDATA")
    .or_else(|_| std::env::var("LOCALAPPDATA"))
    .map(std::path::PathBuf::from)
    .map_err(|_| "Could not resolve application data directory".to_string())?;
  Ok(app_data.join("Veylo").join("history.json"))
}

#[tauri::command]
fn get_task_history() -> Result<Vec<serde_json::Value>, String> {
  let path = history_file()?;
  let Ok(contents) = std::fs::read_to_string(path) else {
    return Ok(Vec::new());
  };
  serde_json::from_str(&contents).map_err(|error| format!("Could not read task history: {error}"))
}

#[tauri::command]
fn record_task(prompt: String, reply: String, tool_used: Option<String>) -> Result<(), String> {
  let path = history_file()?;
  if let Some(parent) = path.parent() {
    std::fs::create_dir_all(parent)
      .map_err(|error| format!("Could not create history directory: {error}"))?;
  }
  let mut history = get_task_history().unwrap_or_default();
  history.insert(0, serde_json::json!({
    "timestamp": chrono::Local::now().to_rfc3339(),
    "prompt": prompt,
    "reply": reply,
    "tool_used": tool_used
  }));
  history.truncate(100);
  std::fs::write(&path, serde_json::to_vec_pretty(&history).map_err(|error| error.to_string())?)
    .map_err(|error| format!("Could not save task history: {error}"))
}

fn levenshtein(left: &str, right: &str) -> usize {
  let left: Vec<char> = left.chars().collect();
  let right: Vec<char> = right.chars().collect();
  let mut previous: Vec<usize> = (0..=right.len()).collect();
  for (i, left_char) in left.iter().enumerate() {
    let mut current = vec![i + 1];
    for (j, right_char) in right.iter().enumerate() {
      current.push(if left_char == right_char {
        previous[j]
      } else {
        1 + current[j].min(previous[j]).min(previous[j + 1])
      });
    }
    previous = current;
  }
  previous[right.len()]
}

fn normalized_name(name: &str) -> String {
  name.to_lowercase()
    .chars()
    .filter(|ch| ch.is_alphanumeric())
    .collect()
}

fn closest_child(directory: &std::path::Path, requested: &str) -> Option<std::path::PathBuf> {
  let requested = normalized_name(requested);
  let mut best: Option<(usize, std::path::PathBuf)> = None;
  let entries = std::fs::read_dir(directory).ok()?;
  for entry in entries.flatten() {
    let name = entry.file_name().to_string_lossy().to_string();
    let candidate = normalized_name(&name);
    let distance = levenshtein(&candidate, &requested);
    let allowed = distance <= 2 || (!requested.is_empty() && candidate.starts_with(&requested))
      || (!candidate.is_empty() && requested.starts_with(&candidate));
    if allowed && best.as_ref().is_none_or(|(best_distance, _)| distance < *best_distance) {
      best = Some((distance, entry.path()));
    }
  }
  best.map(|(_, path)| path)
}

#[cfg(windows)]
fn search_score(name: &str, query: &str) -> Option<i32> {
  let name = name.to_lowercase();
  let query = query.to_lowercase();
  let name = name.trim_end_matches(".lnk").trim_end_matches(".url");
  if name == query {
    Some(100)
  } else if name.starts_with(&query) {
    Some(80)
  } else if name.contains(&query) {
    Some(60)
  } else {
    let candidate_normalized = normalized_name(&name);
    let query_normalized = normalized_name(&query);
    let distance = levenshtein(&candidate_normalized, &query_normalized);
    let threshold = (query_normalized.len() / 4).max(1);
    if distance <= threshold {
      return Some(50 - distance as i32);
    }
    let mut matched = 0;
    for word in query.split_whitespace().filter(|word| word.len() >= 2) {
      if name.contains(word) {
        matched += 1;
      }
    }
    (matched > 0).then(|| matched * 10)
  }
}

#[cfg(windows)]
fn find_and_open_profile_entry(query: String) -> Result<serde_json::Value, String> {
  use std::os::windows::fs::MetadataExt;

  let query = query.trim();
  if query.is_empty() || query.contains(['/', '\\']) || query.contains("..") {
    return Err("Search query must be a name, not a path".to_string());
  }

  let profile = home_directory()?;
  let mut pending = vec![profile.clone()];
  let mut matches: Vec<(i32, std::path::PathBuf)> = Vec::new();
  let mut directories = 0usize;

  while let Some(directory) = pending.pop() {
    if directories >= 5000 {
      break;
    }
    directories += 1;
    let entries = match std::fs::read_dir(&directory) {
      Ok(entries) => entries,
      Err(_) => continue,
    };
    for entry in entries.flatten() {
      let path = entry.path();
      let symlink = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => {
          if metadata.file_attributes() & 0x400 != 0 {
            continue;
          }
          metadata
        }
        Err(_) => continue,
      };
      let name = entry.file_name().to_string_lossy().to_string();
      if let Some(score) = search_score(&name, query) {
        matches.push((score, path.clone()));
        if matches.len() >= 200 {
          matches.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
          matches.truncate(200);
        }
      }
      if symlink.is_dir() {
        pending.push(path);
      }
    }
  }

  matches.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
  let target = matches
    .first()
    .map(|(_, path)| path.clone())
    .ok_or_else(|| format!("No Desktop or user-profile entry matched '{query}'"))?;

  if !target.starts_with(&profile) {
    return Err("Matched path escaped the user profile".to_string());
  }

  let extension = target.extension().and_then(|value| value.to_str()).unwrap_or("").to_lowercase();
  if extension == "exe" {
    std::process::Command::new(&target)
      .spawn()
      .map_err(|error| format!("Could not launch matched executable: {error}"))?;
  } else {
    let explorer = system_root_path("explorer.exe")?;
    std::process::Command::new(explorer)
      .arg(&target)
      .spawn()
      .map_err(|error| format!("Could not open matched entry: {error}"))?;
  }

  Ok(serde_json::json!({
    "query": query,
    "matched": target,
    "candidate_count": matches.len()
  }))
}

#[cfg(not(windows))]
fn find_and_open_profile_entry(query: String) -> Result<serde_json::Value, String> {
  let _ = query;
  Err("Profile entry opening is currently supported only on Windows".to_string())
}

#[tauri::command]
fn find_and_open_profile(query: String) -> Result<serde_json::Value, String> {
  find_and_open_profile_entry(query)
}

#[cfg(windows)]
fn fixed_drive_roots() -> Vec<std::path::PathBuf> {
  ('A'..='Z')
    .filter_map(|letter| {
      let root = std::path::PathBuf::from(format!("{letter}:\\"));
      root.is_dir().then_some(root)
    })
    .collect()
}

#[cfg(windows)]
fn find_and_open_pc_entry(query: String) -> Result<serde_json::Value, String> {
  use std::os::windows::fs::MetadataExt;

  let query = query.trim();
  if query.is_empty() || query.contains(['/', '\\']) || query.contains("..") {
    return Err("Search query must be a name, not a path".to_string());
  }

  let roots = fixed_drive_roots();
  if roots.is_empty() {
    return Err("No accessible Windows drives were found".to_string());
  }

  let mut pending: Vec<(std::path::PathBuf, usize)> =
    roots.iter().cloned().map(|root| (root, 0)).collect();
  let mut matches: Vec<(i32, std::path::PathBuf)> = Vec::new();
  let mut directories = 0usize;

  while let Some((directory, depth)) = pending.pop() {
    if directories >= 50_000 || depth > 24 {
      continue;
    }
    directories += 1;
    let entries = match std::fs::read_dir(&directory) {
      Ok(entries) => entries,
      Err(_) => continue,
    };
    for entry in entries.flatten() {
      let path = entry.path();
      let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => {
          if metadata.file_attributes() & 0x400 != 0 {
            continue;
          }
          metadata
        }
        Err(_) => continue,
      };
      let name = entry.file_name().to_string_lossy().to_string();
      if let Some(score) = search_score(&name, query) {
        matches.push((score, path.clone()));
        if matches.len() >= 500 {
          matches.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
          matches.truncate(500);
        }
      }
      if metadata.is_dir() && depth < 24 {
        pending.push((path, depth + 1));
      }
    }
  }

  matches.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
  let target = matches
    .first()
    .map(|(_, path)| path.clone())
    .ok_or_else(|| format!("No accessible PC entry matched '{query}'"))?;
  let extension = target.extension().and_then(|value| value.to_str()).unwrap_or("").to_lowercase();
  if extension == "exe" {
    std::process::Command::new(&target)
      .spawn()
      .map_err(|error| format!("Could not launch matched executable: {error}"))?;
  } else {
    let explorer = system_root_path("explorer.exe")?;
    std::process::Command::new(explorer)
      .arg(&target)
      .spawn()
      .map_err(|error| format!("Could not open matched entry: {error}"))?;
  }

  Ok(serde_json::json!({
    "query": query,
    "matched": target,
    "candidate_count": matches.len(),
    "directories_searched": directories,
    "drives_searched": roots
  }))
}

#[cfg(not(windows))]
fn find_and_open_pc_entry(query: String) -> Result<serde_json::Value, String> {
  let _ = query;
  Err("Whole-PC entry opening is currently supported only on Windows".to_string())
}

#[tauri::command]
fn find_and_open_pc(query: String) -> Result<serde_json::Value, String> {
  find_and_open_pc_entry(query)
}

#[tauri::command]
fn run_system_action(action: String, confirmed: bool) -> Result<serde_json::Value, String> {
  #[cfg(not(windows))]
  {
    let _ = (action, confirmed);
    return Err("System actions are currently supported only on Windows".to_string());
  }

  #[cfg(windows)]
  {
    let action = action.trim().to_lowercase();
    let system_root = std::env::var("SystemRoot")
      .map(std::path::PathBuf::from)
      .map_err(|_| "SystemRoot is unavailable".to_string())?;
    let explorer = system_root.join("explorer.exe");

    let run = |program: std::path::PathBuf, args: Vec<String>| -> Result<String, String> {
      std::process::Command::new(program)
        .args(args)
        .spawn()
        .map_err(|error| format!("Could not start system action: {error}"))
        .map(|_| "Done".to_string())
    };

    match action.as_str() {
      "shutdown" | "restart" | "sleep" => {
        if !confirmed {
          return Err(format!("CONFIRMATION_REQUIRED:{action}"));
        }
        match action.as_str() {
          "shutdown" => run(
            system_root.join(r"System32\shutdown.exe"),
            vec!["/s".to_string(), "/t".to_string(), "0".to_string()],
          ),
          "restart" => run(
            system_root.join(r"System32\shutdown.exe"),
            vec!["/r".to_string(), "/t".to_string(), "0".to_string()],
          ),
          "sleep" => run(
            system_root.join(r"System32\rundll32.exe"),
            vec!["powrprof.dll,SetSuspendState".to_string(), "0".to_string(), "1".to_string(), "0".to_string()],
          ),
          _ => unreachable!(),
        }.map(|message| serde_json::json!({"reply": message}))
      }
      "dnd" => run(explorer, vec!["ms-settings:quiethours".to_string()])
        .map(|message| serde_json::json!({"reply": message})),
      "hotspot" => run(explorer, vec!["ms-settings:network-mobilehotspot".to_string()])
        .map(|message| serde_json::json!({"reply": message})),
      "wifi" => run(explorer, vec!["ms-settings:network-wifi".to_string()])
        .map(|message| serde_json::json!({"reply": message})),
      "wifi_scan" => {
        let output = std::process::Command::new(system_root.join(r"System32\netsh.exe"))
          .args(["wlan", "show", "networks", "mode=bssid"])
          .output()
          .map_err(|error| format!("Could not scan Wi-Fi networks: {error}"))?;
        Ok(serde_json::json!({
          "reply": "Wi-Fi scan complete",
          "output": String::from_utf8_lossy(&output.stdout).to_string()
        }))
      }
      "store_updates" => run(explorer, vec!["ms-windows-store://downloadsandupdates".to_string()])
        .map(|message| serde_json::json!({"reply": message})),
      "check_store_updates" => run(explorer, vec!["ms-windows-store://downloadsandupdates".to_string()])
        .map(|message| serde_json::json!({"reply": message})),
      _ => Err("Unknown system action".to_string()),
    }
  }
}

#[tauri::command]
fn get_pc_time() -> Result<String, String> {
  Ok(chrono::Local::now().format("%A, %B %-d, %Y at %-I:%M:%S %p").to_string())
}

#[tauri::command]
fn lock_pc() -> Result<String, String> {
  #[cfg(not(windows))]
  {
    return Err("Lock screen is supported only on Windows".to_string());
  }

  #[cfg(windows)]
  {
    unsafe {
      if windows_sys::Win32::System::Shutdown::LockWorkStation() == 0 {
        return Err("Windows refused to lock the workstation".to_string());
      }
    }
    Ok("PC locked".to_string())
  }
}

#[tauri::command]
fn set_volume(action: String) -> Result<String, String> {
  #[cfg(not(windows))]
  {
    let _ = action;
    return Err("Volume control is currently supported only on Windows".to_string());
  }

  #[cfg(windows)]
  {
    if let Ok(level) = action.parse::<u32>() {
      if level > 100 {
        return Err("Volume level must be between 0 and 100".to_string());
      }
      use windows::Win32::Media::Audio::{
        eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
      };
      use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
      use windows::Win32::System::Com::{
        CoInitializeEx, CoCreateInstance, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
      };

      unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator =
          CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(|error| format!("Could not initialize audio device: {error}"))?;
        let device = enumerator
          .GetDefaultAudioEndpoint(eRender, eMultimedia)
          .map_err(|error| format!("Could not find output device: {error}"))?;
        let endpoint: IAudioEndpointVolume = device
          .Activate(CLSCTX_ALL, None)
          .map_err(|error| format!("Could not activate volume control: {error}"))?;
        endpoint
          .SetMasterVolumeLevelScalar(level as f32 / 100.0, std::ptr::null())
          .map_err(|error| format!("Could not set volume: {error}"))?;
        endpoint.SetMute(false, std::ptr::null()).ok();
        CoUninitialize();
      }
      return Ok(format!("Volume set to {level}%"));
    }

    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
      keybd_event, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP, KEYEVENTF_KEYUP,
    };
    let key = match action.to_lowercase().as_str() {
      "up" => VK_VOLUME_UP,
      "down" => VK_VOLUME_DOWN,
      "mute" => VK_VOLUME_MUTE,
      _ => return Err("Volume action must be up, down, or mute".to_string()),
    };
    unsafe {
      keybd_event(key as u8, 0, 0, 0);
      keybd_event(key as u8, 0, KEYEVENTF_KEYUP, 0);
    }
    Ok(format!("Volume {action}"))
  }
}

#[tauri::command]
fn set_brightness(action: String) -> Result<String, String> {
  #[cfg(not(windows))]
  {
    let _ = action;
    return Err("Brightness control is currently supported only on Windows".to_string());
  }

  #[cfg(windows)]
  {
    let action = action.trim().to_lowercase();
    let script = if let Ok(level) = action.parse::<u32>() {
      if level > 100 {
        return Err("Brightness level must be between 0 and 100".to_string());
      }
      format!(
        "$methods=Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods; if(!$methods){{exit 2}}; foreach($m in $methods){{$m.SetBrightness(1,{level}) | Out-Null}}"
      )
    } else if action == "up" || action == "down" {
      let delta = if action == "up" { 10 } else { -10 };
      format!(
        "$methods=Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods; $current=Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness | Select-Object -First 1 -ExpandProperty CurrentBrightness; $level=[Math]::Max(0,[Math]::Min(100,$current+({delta}))); foreach($m in $methods){{$m.SetBrightness(1,[uint32]$level) | Out-Null}}"
      )
    } else {
      return Err("Brightness action must be a percentage, up, or down".to_string());
    };

    let output = std::process::Command::new("powershell")
      .args(["-NoProfile", "-NonInteractive", "-Command", &script])
      .output()
      .map_err(|error| format!("Could not run brightness control: {error}"))?;
    if output.status.success() {
      Ok(format!("Brightness {action}"))
    } else {
      Err(format!(
        "Brightness control failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
      ))
    }
  }
}

#[tauri::command]
fn create_desktop_folder_nested(name: String, parent: Option<String>) -> Result<String, String> {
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
  let mut path = desktop;
  if let Some(parent) = parent {
    let parent = parent.trim();
    if parent.is_empty()
      || matches!(parent, "." | "..")
      || parent.contains(['/', '\\'])
      || parent.len() >= 2 && parent.as_bytes()[1] == b':'
    {
      return Err("Invalid parent folder name".to_string());
    }
    path = closest_child(&path, parent).unwrap_or_else(|| path.join(parent));
  }
  if let Some(existing) = closest_child(&path, name) {
    if existing.is_dir() {
      path = existing;
    } else {
      path = path.join(name);
    }
  } else {
    path = path.join(name);
  }
  std::fs::create_dir_all(&path)
    .map_err(|error| format!("Could not create desktop folder: {error}"))?;
  Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn create_desktop_folder(name: String) -> Result<String, String> {
  create_desktop_folder_nested(name, None)
}

#[tauri::command]
fn delete_desktop_entry(name: String, parent: Option<String>, confirmed: bool) -> Result<String, String> {
  let name = name.trim();
  if name.is_empty()
    || matches!(name, "." | "..")
    || name.contains(['/', '\\'])
    || name.len() >= 2 && name.as_bytes()[1] == b':'
  {
    return Err("Invalid folder or file name".to_string());
  }

  let desktop = std::env::var("USERPROFILE")
    .ok()
    .map(std::path::PathBuf::from)
    .map(|home| home.join("Desktop"))
    .ok_or_else(|| "Could not resolve Desktop directory".to_string())?;
  let mut folder = desktop;
  if let Some(parent) = parent {
    let parent = parent.trim();
    if parent.is_empty()
      || matches!(parent, "." | "..")
      || parent.contains(['/', '\\'])
      || parent.len() >= 2 && parent.as_bytes()[1] == b':'
    {
      return Err("Invalid parent folder name".to_string());
    }
    folder = closest_child(&folder, parent)
      .ok_or_else(|| format!("Desktop parent '{parent}' was not found"))?;
  }
  let target = closest_child(&folder, name)
    .ok_or_else(|| format!("Desktop entry '{name}' was not found"))?;
  if !target.starts_with(&folder) {
    return Err("Resolved entry escaped the requested Desktop folder".to_string());
  }
  if !confirmed {
    return Err(format!("CONFIRMATION_REQUIRED:Delete {}", target.display()));
  }
  let target_metadata = std::fs::symlink_metadata(&target)
    .map_err(|error| format!("Could not inspect Desktop entry: {error}"))?;
  if target_metadata.is_dir() {
    std::fs::remove_dir_all(&target)
      .map_err(|error| format!("Could not delete folder: {error}"))?;
  } else {
    std::fs::remove_file(&target)
      .map_err(|error| format!("Could not delete file: {error}"))?;
  }
  Ok(target.to_string_lossy().to_string())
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
    let mut query = app.trim().to_lowercase();
    for phrase in [
      "for me", "please", "can you", "could you", "open", "launch", "start",
    ] {
      query = query
        .replace(&format!("{phrase} "), "")
        .replace(&format!(" {phrase}"), "")
        .trim()
        .to_string();
    }
    query = query
      .trim_end_matches(['.', '!', '?'])
      .trim()
      .to_string();
    if query == "start" || query == "start menu" {
      let shell = system_root_path("explorer.exe")?;
      std::process::Command::new(shell)
        .arg("shell:::{2559a1f4-21d7-11d4-bdaf-00c04f60b9f0}")
        .spawn()
        .map_err(|error| format!("Could not open Start menu: {error}"))?;
      return Ok("Opened Start menu".to_string());
    }
    if query.is_empty() || query.contains(['\\', '/']) || query.contains("..") {
      return Err("App name must be provided without a path".to_string());
    }

    if let Some(shortcut) = find_shortcut(&query) {
      let shell = system_root_path("explorer.exe")?;
      std::process::Command::new(shell)
        .arg(shortcut)
        .spawn()
        .map_err(|error| format!("Could not open app shortcut: {error}"))?;
      return Ok(format!("Opened {}", query));
    }

    if let Some(executable) = registered_app_path(&query) {
      std::process::Command::new(executable)
        .spawn()
        .map_err(|error| format!("Could not launch registered app: {error}"))?;
      return Ok(format!("Opened {}", query));
    }

    Err(format!("No registered app or Start Menu shortcut matched '{query}'"))
  }
}

#[tauri::command]
fn close_app(app: String) -> Result<String, String> {
  #[cfg(not(windows))]
  {
    let _ = app;
    return Err("Closing apps is supported only on Windows".to_string());
  }

  #[cfg(windows)]
  {
    let mut app = app.trim().to_lowercase();
    for filler in [
      "the ", "app ", "application ", "for screenshot", "on my taskbar", "for me",
      "please", "close", "can you", "could you",
    ] {
      app = app.replace(filler, " ").trim().to_string();
    }
    app = app.split_whitespace().collect::<Vec<_>>().join(" ");
    app = if app.contains("snipping") {
      "snipping tool".to_string()
    } else {
      app
    };
    let process_name = match app.as_str() {
      "chrome" | "google chrome" => "chrome",
      "edge" | "microsoft edge" => "msedge",
      "notepad" => "notepad",
      "calculator" | "calc" => "calculator",
      "code" | "vs code" | "visual studio code" => "code",
      "spotify" => "spotify",
      "discord" => "discord",
      "obs" | "obs studio" => "obs64",
      "task manager" => "taskmgr",
      "explorer" | "file explorer" => "explorer",
      "snipping tool" | "snip and sketch" => "SnippingTool",
      _ => return Err(format!("Close app '{app}' is not in the allowlist")),
    };

    let system_root = std::env::var("SystemRoot")
      .map(std::path::PathBuf::from)
      .map_err(|_| "SystemRoot is unavailable".to_string())?;
    let output = std::process::Command::new(system_root.join(r"System32\taskkill.exe"))
      .args(["/IM", &format!("{process_name}.exe"), "/T", "/F"])
      .output()
      .map_err(|error| format!("Could not close app: {error}"))?;
    if output.status.success() {
      Ok(format!("Closed {app}"))
    } else {
      let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
      if stderr.contains("not found") || stderr.contains("no running") {
        Ok(format!("{app} was not running"))
      } else {
        Err(format!("Could not close {app}: {stderr}"))
      }
    }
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
  let response = reqwest::Client::builder()
    .timeout(std::time::Duration::from_secs(12))
    .build()
    .map_err(|error| format!("Could not create Gemini client: {error}"))?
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

async fn gemini_grounded_lookup(app: &str) -> Result<serde_json::Value, String> {
  let api_key = load_gemini_key()?;
  let model = gemini_model();
  let endpoint_path = format!("/v1beta/models/{model}:generateContent");
  let endpoint = format!("https://generativelanguage.googleapis.com{endpoint_path}");
  let prompt = format!(
    "Research {app:?} for installing or opening it on Windows. Use web grounding and official sources only. Return ONLY valid JSON with keys: app, winget_id (string or null), official_source (string or null), summary (string), confidence (number 0-1), can_open (boolean). Never include shell commands or executable paths."
  );
  let response = reqwest::Client::builder()
    .timeout(std::time::Duration::from_secs(20))
    .build()
    .map_err(|error| format!("Could not create Gemini client: {error}"))?
    .post(endpoint)
    .header("x-goog-api-key", api_key)
    .json(&serde_json::json!({
      "contents": [{ "parts": [{ "text": prompt }] }],
      "tools": [{ "google_search": {} }]
    }))
    .send()
    .await
    .map_err(|error| format!("Grounded lookup failed: {error}"))?;
  let status = response.status();
  let body = response.json::<serde_json::Value>().await
    .map_err(|error| format!("Could not read grounded lookup: {error}"))?;
  if !status.is_success() {
    let message = body.pointer("/error/message").and_then(serde_json::Value::as_str).unwrap_or("Lookup returned an error");
    return Err(format!("Gemini lookup error ({status}): {message}"));
  }
  let text = gemini_text(&body).ok_or_else(|| "Grounded lookup returned no text".to_string())?;
  parse_json_object(&text).ok_or_else(|| "Grounded lookup did not return valid JSON".to_string())
}

#[tauri::command]
async fn lookup_app(app: String) -> Result<serde_json::Value, String> {
  let app = app.trim();
  if app.is_empty() || app.contains(['/', '\\']) || app.contains("..") {
    return Err("App name must not be a path".to_string());
  }
  gemini_grounded_lookup(app).await
}

fn valid_winget_id(package_id: &str) -> bool {
  !package_id.is_empty()
    && package_id.len() <= 160
    && package_id.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

#[tauri::command]
fn install_app(package_id: String) -> Result<serde_json::Value, String> {
  if !valid_winget_id(&package_id) {
    return Err("Invalid Winget package ID".to_string());
  }
  #[cfg(not(windows))]
  {
    let _ = package_id;
    return Err("App installation is supported only on Windows".to_string());
  }
  #[cfg(windows)]
  {
    let system_root = std::env::var("SystemRoot")
      .map(std::path::PathBuf::from)
      .map_err(|_| "SystemRoot is unavailable".to_string())?;
    let winget = system_root.join(r"System32\winget.exe");
    let output = std::process::Command::new(winget)
      .args([
        "install",
        "--exact",
        "--id",
        package_id.as_str(),
        "--accept-package-agreements",
        "--accept-source-agreements",
      ])
      .output()
      .map_err(|error| format!("Could not start Winget: {error}"))?;
    Ok(serde_json::json!({
      "success": output.status.success(),
      "exit_code": output.status.code(),
      "stdout": String::from_utf8_lossy(&output.stdout).to_string(),
      "stderr": String::from_utf8_lossy(&output.stderr).to_string()
    }))
  }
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
    "lock_pc" => Ok(serde_json::json!(lock_pc()?)),
    "set_volume" => {
      let action = args.get("action").and_then(serde_json::Value::as_str).unwrap_or("");
      Ok(serde_json::json!(set_volume(action.to_string())?))
    }
    "set_brightness" => {
      let action = args.get("action").and_then(serde_json::Value::as_str).unwrap_or("");
      Ok(serde_json::json!(set_brightness(action.to_string())?))
    }
    "create_desktop_folder" => {
      let raw_name = args.get("name").and_then(serde_json::Value::as_str).unwrap_or("");
      let parent_arg = args.get("parent").and_then(serde_json::Value::as_str);
      let (parent, name) = if let Some(parent) = parent_arg.filter(|value| !value.trim().is_empty()) {
        (Some(parent.trim().to_string()), raw_name.trim().to_string())
      } else if raw_name.contains(['/', '\\']) {
        let normalized = raw_name.replace('\\', "/");
        let mut components = normalized.split('/').filter(|component| !component.is_empty());
        let parent = components.next().map(str::to_string);
        let name = components.next_back().unwrap_or("").to_string();
        (parent, name)
      } else {
        (None, raw_name.trim().to_string())
      };
      Ok(serde_json::json!(create_desktop_folder_nested(name, parent)?))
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
    "open_app" => {
      let app = args.get("app").and_then(serde_json::Value::as_str).unwrap_or("");
      Ok(serde_json::json!(open_app(app.to_string())?))
    }
    "close_app" => {
      let app = args.get("app").and_then(serde_json::Value::as_str).unwrap_or("");
      Ok(serde_json::json!(close_app(app.to_string())?))
    }
    "find_and_open_profile" => {
      let query = args.get("query").and_then(serde_json::Value::as_str).unwrap_or("");
      find_and_open_profile(query.to_string())
    }
    "find_and_open_pc" => {
      let query = args.get("query").and_then(serde_json::Value::as_str).unwrap_or("");
      find_and_open_pc(query.to_string())
    }
    _ => Err(format!("Tool '{tool}' is not allowed")),
  }
}

#[tauri::command]
fn execute_veylo_action(action: String, payload: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
  let payload = payload.unwrap_or_else(|| serde_json::json!({}));
  match execute_local_tool(&action, &payload) {
    Ok(result) => Ok(serde_json::json!({
      "ok": true,
      "action": action,
      "message": "Action completed",
      "result": result
    })),
    Err(error) => Ok(serde_json::json!({
      "ok": false,
      "action": action,
      "message": error
    })),
  }
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
  text.get(..prefix.len())
    .filter(|candidate| candidate.to_lowercase() == prefix.to_lowercase())
    .map(|_| &text[prefix.len()..])
}

fn find_case_insensitive(text: &str, needle: &str) -> Option<usize> {
  let lower = text.to_lowercase();
  let needle = needle.to_lowercase();
  lower.find(&needle)
}

fn fast_local_intent(prompt: &str) -> Option<(&'static str, serde_json::Value)> {
  let lower = prompt.to_lowercase();
  if lower.starts_with("close ") {
    let app = prompt.get("close ".len()..)?.trim().trim_end_matches(['.', '!', '?']);
    return (!app.is_empty()).then(|| ("close_app", serde_json::json!({"app": app})));
  }
  if lower.contains("brightness")
    || lower.contains("rightness")
    || lower.contains("brighness")
    || lower.contains("bright ness")
  {
    let action = if lower.contains("down") || lower.contains("lower") || lower.contains("decrease") {
      "down".to_string()
    } else if lower.contains("up") || lower.contains("higher") || lower.contains("increase") {
      "up".to_string()
    } else if let Some(level) = prompt
      .split_whitespace()
      .filter_map(|word| word.trim_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok())
      .next()
    {
      level.to_string()
    } else {
      "up".to_string()
    };
    return Some(("set_brightness", serde_json::json!({"action": action})));
  }
  if lower.contains("volume") || lower.contains("speaker") {
    if let Some(level) = prompt
      .split_whitespace()
      .filter_map(|word| word.trim_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok())
      .next()
    {
      return Some(("set_volume", serde_json::json!({"action": level.to_string()})));
    }
    let action = if lower.contains("mute") && !lower.contains("unmute") {
      "mute"
    } else if lower.contains("down") || lower.contains("lower") || lower.contains("decrease") {
      "down"
    } else if lower.contains("up") || lower.contains("raise") || lower.contains("increase") {
      "up"
    } else {
      return None;
    };
    return Some(("set_volume", serde_json::json!({"action": action})));
  }
  if lower.contains("what time") || lower.contains("current time") || lower.contains("what is the time") {
    return Some(("get_pc_time", serde_json::json!({})));
  }

  if lower.starts_with("create ") {
    let create_index = find_case_insensitive(prompt, "create")?;
    let mut remainder = prompt.get(create_index + "create".len()..)?.trim();
    if let Some(rest) = strip_prefix_ci(remainder, "a ") {
      remainder = rest.trim();
    }
    for prefix in ["subfolder ", "folder "] {
      if let Some(rest) = strip_prefix_ci(remainder, prefix) {
        remainder = rest.trim();
        break;
      }
    }

    for separator in [" inside ", " in ", " under ", " within "] {
      if let Some(index) = find_case_insensitive(remainder, separator) {
        let name = remainder.get(..index)?.trim();
        let parent = remainder.get(index + separator.len()..)?.trim();
        if !name.is_empty() && !parent.is_empty() {
          return Some(("create_desktop_folder", serde_json::json!({"name": name, "parent": parent.trim_end_matches(['.', '!', '?'])})));
        }
      }
    }

    let mut name = remainder;
    if let Some(rest) = strip_prefix_ci(name, "named ") {
      name = rest;
    } else if let Some(rest) = strip_prefix_ci(name, "called ") {
      name = rest;
    }
    for location in [" on my desktop", " on desktop", " on the desktop"] {
      if let Some(index) = find_case_insensitive(name, location) {
        name = name.get(..index).unwrap_or(name).trim();
        break;
      }
    }
    let name = name.trim().trim_end_matches(['.', '!', '?']);
    if !name.is_empty() {
      return Some(("create_desktop_folder", serde_json::json!({"name": name})));
    }
  }

  if lower.starts_with("find and open ") {
    let query = prompt.get("find and open ".len()..)?.trim().trim_end_matches(['.', '!', '?']);
    return (!query.is_empty()).then(|| ("find_and_open_pc", serde_json::json!({"query": query})));
  }

  if lower.starts_with("open ") {
    let app = prompt.get("open ".len()..)?.trim().trim_end_matches(['.', '!', '?']);
    return (!app.is_empty()).then(|| ("open_app", serde_json::json!({"app": app})));
  }

  None
}

fn local_tool_reply(tool: &str, result: &serde_json::Value) -> String {
  match tool {
    "get_pc_time" => result.as_str()
      .map(|time| format!("The local time is {time}."))
      .unwrap_or_else(|| "I got the local time.".to_string()),
    "get_pc_summary" => {
      let os = result.get("os").and_then(serde_json::Value::as_str).unwrap_or("unknown");
      let arch = result.get("arch").and_then(serde_json::Value::as_str).unwrap_or("unknown");
      let hostname = result.get("hostname").and_then(|v| v.as_str()).unwrap_or("unknown");
      let username = result.get("username").and_then(|v| v.as_str()).unwrap_or("unknown");
      format!("This is a {os} {arch} PC named {hostname}, running as {username}.")
    }
    "list_folder_names" => result.as_array()
      .map(|names| {
        let names: Vec<&str> = names.iter().filter_map(serde_json::Value::as_str).collect();
        if names.is_empty() {
          "That folder is empty.".to_string()
        } else {
          format!("I found {} entries: {}.", names.len(), names.join(", "))
        }
      })
      .unwrap_or_else(|| "I could not read that folder.".to_string()),
    "lock_pc" => "Locking the PC.".to_string(),
    "create_desktop_folder" => "Done — folder created.".to_string(),
    "open_app" | "open_allowlisted_app" | "close_app" => "Done.".to_string(),
    "set_volume" => "Done.".to_string(),
    "set_brightness" => "Done.".to_string(),
    "find_and_open_profile" | "find_and_open_pc" => "Done.".to_string(),
    _ => "The action completed.".to_string(),
  }
}

#[tauri::command]
async fn ask_veylo(prompt: String, context: Option<String>) -> Result<serde_json::Value, String> {
  let prompt = prompt.trim();
  if prompt.is_empty() {
    return Err("Prompt cannot be empty".to_string());
  }
  let context_prefix = context
    .filter(|value| !value.trim().is_empty())
    .map(|value| format!("Conversation memory:\n{value}\n\n"))
    .unwrap_or_default();

  if let Some((tool, args)) = fast_local_intent(prompt) {
    let result = execute_local_tool(tool, &args)?;
    return Ok(serde_json::json!({
      "reply": local_tool_reply(tool, &result),
      "tool_used": tool,
      "result": result
    }));
  }

  let tool_prompt = format!(
    "{context_prefix}You are Veylo. Reply normally and conversationally when the user asks a question or chats. Use a tool only when the request clearly requires current local PC information or a PC action. Available tools: lock_pc(args {{}}), get_pc_time(args {{}}), set_volume(args {{action:\"up\"|\"down\"|\"mute\"|\"0..100\"}}), set_brightness(args {{action:\"up\"|\"down\"|\"0..100\"}}), create_desktop_folder(args {{name, parent?}}), get_pc_summary(args {{}}), list_folder_names(args {{folder}}), open_allowlisted_app(args {{app}}), open_app(args {{app}}), close_app(args {{app}}), find_and_open_profile(args {{query}}), find_and_open_pc(args {{query}}). Use close_app for closing allowlisted running apps. If a tool is needed, respond ONLY with JSON {{\"tool\":\"tool_name\",\"args\":{{...}}}}. Otherwise respond ONLY with JSON {{\"reply\":\"...\"}}. Never choose get_pc_summary for ordinary conversation or when the user is not asking about this PC. Never claim an action occurred unless a tool was executed. User request: {prompt}"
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
  let dispatched = execute_veylo_action(tool.to_string(), Some(args))?;
  if dispatched.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
    return Err(dispatched.get("message")
      .and_then(serde_json::Value::as_str)
      .unwrap_or("The local action failed")
      .to_string());
  }
  let result = dispatched.get("result").cloned().unwrap_or(serde_json::json!(null));
  Ok(serde_json::json!({
    "reply": local_tool_reply(tool, &result),
    "tool_used": tool,
    "result": result
  }))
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
      lookup_app,
      install_app,
      get_pc_summary,
      list_folder_names,
      open_allowlisted_app,
      open_app,
      close_app,
      get_pc_time,
      lock_pc,
      execute_veylo_action,
      set_volume,
      set_brightness,
      create_desktop_folder,
      find_and_open_profile,
      find_and_open_pc,
      run_system_action,
      get_task_history,
      record_task,
      delete_desktop_entry
    ])
    .run(tauri::generate_context!())
    .expect("error while building tauri application");
}
