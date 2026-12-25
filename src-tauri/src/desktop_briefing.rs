use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{Datelike, Duration, Local, NaiveTime, TimeZone, Timelike};

fn home_directory() -> Result<PathBuf, String> {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        if !profile.trim().is_empty() {
            return Ok(PathBuf::from(profile));
        }
    }
    if let (Ok(drive), Ok(path)) = (std::env::var("HOMEDRIVE"), std::env::var("HOMEPATH")) {
        let profile = format!("{drive}{path}");
        if !profile.trim().is_empty() {
            return Ok(PathBuf::from(profile));
        }
    }
    Err("Could not determine the user's home directory".to_string())
}

fn veylo_dir() -> Result<PathBuf, String> {
    let app_data = std::env::var("APPDATA")
        .or_else(|_| std::env::var("LOCALAPPDATA"))
        .map(PathBuf::from)
        .map_err(|_| "Could not resolve application data directory".to_string())?;
    let dir = app_data.join("Veylo");
    std::fs::create_dir_all(&dir).map_err(|error| format!("Could not create Veylo settings folder: {error}"))?;
    Ok(dir)
}

fn settings_path() -> Result<PathBuf, String> {
    Ok(veylo_dir()?.join("settings.json"))
}

fn read_settings() -> serde_json::Value {
    let Ok(path) = settings_path() else {
        return serde_json::json!({});
    };
    std::fs::read_to_string(path)
        .ok()
        .and_then(|contents| serde_json::from_str(&contents).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

fn write_settings(settings: &serde_json::Value) -> Result<(), String> {
    let path = settings_path()?;
    std::fs::write(path, serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?)
        .map_err(|error| format!("Could not save settings: {error}"))
}

pub fn friendly_time(dt: chrono::DateTime<Local>) -> String {
    let weekday = match dt.weekday() {
        chrono::Weekday::Mon => "Monday",
        chrono::Weekday::Tue => "Tuesday",
        chrono::Weekday::Wed => "Wednesday",
        chrono::Weekday::Thu => "Thursday",
        chrono::Weekday::Fri => "Friday",
        chrono::Weekday::Sat => "Saturday",
        chrono::Weekday::Sun => "Sunday",
    };
    let month = match dt.month() {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        _ => "December",
    };
    let hour = dt.hour();
    let hour12 = match hour % 12 {
        0 => 12,
        value => value,
    };
    let suffix = if hour < 12 { "AM" } else { "PM" };
    format!(
        "{weekday}, {month} {}, {} at {}:{:02} {}",
        dt.day(),
        dt.year(),
        hour12,
        dt.minute(),
        suffix
    )
}

pub fn clock_text() -> String {
    friendly_time(Local::now())
}

#[tauri::command]
pub fn set_home_city(city: String) -> Result<String, String> {
    let city = city.trim();
    if city.chars().count() > 80 || city.chars().any(|ch| ch.is_control()) {
        return Err("Use a normal city name, up to 80 characters.".to_string());
    }
    let mut settings = read_settings();
    if city.is_empty() {
        settings.as_object_mut().map(|map| map.remove("city"));
    } else {
        settings["city"] = serde_json::Value::String(city.to_string());
    }
    write_settings(&settings)?;
    if city.is_empty() {
        Ok("Weather city cleared.".to_string())
    } else {
        Ok(format!("Weather city set to {city}."))
    }
}

#[tauri::command]
pub fn clear_local_history() -> Result<String, String> {
    let path = veylo_dir()?.join("history.json");
    if path.exists() {
        std::fs::remove_file(&path).map_err(|error| format!("Could not clear history: {error}"))?;
    }
    Ok("Cleared Veylo's saved task history.".to_string())
}

fn saved_city() -> Option<String> {
    read_settings()
        .get("city")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|city| !city.is_empty())
        .map(str::to_string)
}

fn explorer_path() -> Result<PathBuf, String> {
    let root = std::env::var("SystemRoot").map_err(|_| "SystemRoot is unavailable".to_string())?;
    let path = PathBuf::from(root).join("explorer.exe");
    if path.is_file() {
        Ok(path)
    } else {
        Err("Could not find explorer.exe".to_string())
    }
}

pub fn normalize_website(value: &str) -> Result<String, String> {
    let value = value.trim().trim_end_matches(['.', '!', '?']);
    if value.is_empty() || value.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
        return Err("Website must be a single http or https address.".to_string());
    }
    let lower = value.to_lowercase();
    let url = if lower.starts_with("https://") || lower.starts_with("http://") {
        value.to_string()
    } else if looks_like_domain(value) {
        format!("https://{value}")
    } else {
        return Err("That does not look like a website.".to_string());
    };
    if url.len() > 300 || !(url.to_lowercase().starts_with("https://") || url.to_lowercase().starts_with("http://")) {
        return Err("Only http and https websites can be opened.".to_string());
    }
    Ok(url)
}

fn looks_like_domain(value: &str) -> bool {
    let host = value.split(['/', '?', '#']).next().unwrap_or(value);
    let mut parts = host.split('.');
    let Some(name) = parts.next() else {
        return false;
    };
    let Some(tld) = parts.next() else {
        return false;
    };
    !name.is_empty()
        && tld.len() >= 2
        && host
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '-')
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '/' | '?' | '=' | '&' | '%' | '_' | '#' | ':' | '~'))
}

#[tauri::command]
pub fn open_website(url: String) -> Result<String, String> {
    let url = normalize_website(&url)?;
    #[cfg(not(windows))]
    {
        let _ = url;
        return Err("Opening websites is currently supported only on Windows".to_string());
    }
    #[cfg(windows)]
    {
        std::process::Command::new(explorer_path()?)
            .arg(&url)
            .spawn()
            .map_err(|error| format!("Could not open website: {error}"))?;
        Ok(format!("Opened {url}"))
    }
}

pub fn known_folder_key(value: &str) -> Option<&'static str> {
    match value.trim().trim_end_matches(['.', '!', '?']).to_lowercase().as_str() {
        "downloads" | "download" | "my downloads" | "the downloads folder" => Some("downloads"),
        "documents" | "document" | "docs" | "my documents" | "the documents folder" => Some("documents"),
        "desktop" | "my desktop" | "the desktop" => Some("desktop"),
        "pictures" | "photos" | "my pictures" | "the pictures folder" => Some("pictures"),
        "videos" | "my videos" | "the videos folder" => Some("videos"),
        "music" | "my music" | "the music folder" => Some("music"),
        "file explorer" | "explorer" | "this pc" | "my computer" | "home" | "my files" => Some("home"),
        _ => None,
    }
}

#[tauri::command]
pub fn open_known_folder(folder: String) -> Result<String, String> {
    let key = known_folder_key(&folder).ok_or_else(|| "That folder is not in the allowlist.".to_string())?;
    #[cfg(not(windows))]
    {
        let _ = key;
        return Err("Opening folders is currently supported only on Windows".to_string());
    }
    #[cfg(windows)]
    {
        let home = home_directory()?;
        let target = match key {
            "desktop" => home.join("Desktop"),
            "documents" => home.join("Documents"),
            "downloads" => home.join("Downloads"),
            "pictures" => home.join("Pictures"),
            "videos" => home.join("Videos"),
            "music" => home.join("Music"),
            "home" => home,
            _ => return Err("That folder is not in the allowlist.".to_string()),
        };
        if !target.is_dir() {
            return Err(format!("{} is not available on this PC.", target.display()));
        }
        std::process::Command::new(explorer_path()?)
            .arg(&target)
            .spawn()
            .map_err(|error| format!("Could not open folder: {error}"))?;
        Ok(format!("Opened {key}"))
    }
}

fn library_roots() -> Vec<(String, PathBuf)> {
    let Ok(home) = home_directory() else {
        return Vec::new();
    };
    let mut roots = Vec::new();
    for (label, folder) in [
        ("Desktop", "Desktop"),
        ("Documents", "Documents"),
        ("Downloads", "Downloads"),
        ("Pictures", "Pictures"),
        ("Videos", "Videos"),
        ("Music", "Music"),
    ] {
        let path = home.join(folder);
        if path.is_dir() {
            roots.push((label.to_string(), path));
        }
    }
    let onedrive = home.join("OneDrive");
    if onedrive.is_dir() {
        roots.push(("OneDrive".to_string(), onedrive));
    }
    roots
}

fn skip_directory(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.starts_with('.')
        || matches!(
            lower.as_str(),
            "node_modules"
                | "appdata"
                | "application data"
                | "$recycle.bin"
                | "windows"
                | "program files"
                | "program files (x86)"
                | "programdata"
        )
}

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
        None
    }
}

fn blocked_program(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_lowercase()
            .as_str(),
        "exe" | "bat" | "cmd" | "ps1" | "msi" | "scr" | "com" | "js" | "vbs"
    )
}

struct FoundFile {
    score: i32,
    label: String,
    path: PathBuf,
    modified: Option<SystemTime>,
}

fn walk_libraries(query: Option<&str>, since: Option<SystemTime>, limit: usize) -> Vec<FoundFile> {
    #[cfg(windows)]
    use std::os::windows::fs::MetadataExt;

    let mut found = Vec::new();
    let mut directories = 0usize;
    for (label, root) in library_roots() {
        let mut pending = vec![(root, 0usize)];
        while let Some((directory, depth)) = pending.pop() {
            if directories >= 2500 || found.len() >= limit {
                break;
            }
            directories += 1;
            let entries = match std::fs::read_dir(&directory) {
                Ok(entries) => entries,
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                if found.len() >= limit {
                    break;
                }
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                #[cfg(windows)]
                let metadata = match std::fs::symlink_metadata(&path) {
                    Ok(metadata) => {
                        if metadata.file_attributes() & 0x400 != 0 {
                            continue;
                        }
                        metadata
                    }
                    Err(_) => continue,
                };
                #[cfg(not(windows))]
                let metadata = match std::fs::symlink_metadata(&path) {
                    Ok(metadata) => metadata,
                    Err(_) => continue,
                };
                if metadata.is_dir() {
                    if depth < 4 && !skip_directory(&name) {
                        pending.push((path, depth + 1));
                    }
                    continue;
                }
                if query.is_some_and(|query| search_score(&name, query).is_none()) {
                    continue;
                }
                let modified = metadata.modified().ok();
                if since.is_some_and(|since| modified.is_none_or(|modified| modified < since)) {
                    continue;
                }
                let score = query.and_then(|query| search_score(&name, query)).unwrap_or(1);
                found.push(FoundFile {
                    score,
                    label: label.clone(),
                    path,
                    modified,
                });
            }
        }
    }
    found.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then(right.modified.cmp(&left.modified))
    });
    found.truncate(limit);
    found
}

fn stamp(modified: Option<SystemTime>) -> String {
    modified
        .and_then(|modified| modified.duration_since(SystemTime::UNIX_EPOCH).ok())
        .and_then(|duration| Local.timestamp_opt(duration.as_secs() as i64, 0).single())
        .map(friendly_time)
        .unwrap_or_else(|| "Unknown time".to_string())
}

#[tauri::command]
pub fn search_files(query: String) -> Result<serde_json::Value, String> {
    let query = query.trim().trim_end_matches(['.', '!', '?']).to_string();
    if query.is_empty() || query.contains(['/', '\\']) || query.contains("..") {
        return Err("Tell me a file name to search for. I only search your personal folders.".to_string());
    }
    let matches: Vec<_> = walk_libraries(Some(&query), None, 8)
        .into_iter()
        .map(|item| {
            serde_json::json!({
                "name": item.path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default(),
                "folder": item.label,
                "modified": stamp(item.modified),
                "path": item.path,
            })
        })
        .collect();
    if matches.is_empty() {
        return Err(format!("No file in Desktop, Documents, Downloads, Pictures, Videos, Music, or OneDrive matched '{query}'."));
    }
    Ok(serde_json::json!({ "query": query, "matches": matches }))
}

pub fn open_library_match(query: String) -> Result<serde_json::Value, String> {
    let query = query.trim().trim_end_matches(['.', '!', '?']).to_string();
    if query.is_empty() || query.contains(['/', '\\']) || query.contains("..") {
        return Err("Search query must be a file name, not a path.".to_string());
    }
    let Some(item) = walk_libraries(Some(&query), None, 8).into_iter().next() else {
        return Err(format!("No personal file matched '{query}'."));
    };
    if item.score < 60 {
        return Err("I need a closer file name before I open anything.".to_string());
    }
    if blocked_program(&item.path) {
        return Err("I won't launch programs from a file search. Ask me to open the app by name.".to_string());
    }
    #[cfg(windows)]
    {
        std::process::Command::new(explorer_path()?)
            .arg(&item.path)
            .spawn()
            .map_err(|error| format!("Could not open that file: {error}"))?;
    }
    #[cfg(not(windows))]
    {
        return Err("Opening files is currently supported only on Windows".to_string());
    }
    Ok(serde_json::json!({
        "query": query,
        "matched": item.path,
        "folder": item.label
    }))
}

fn weather_phrase(code: i64) -> &'static str {
    match code {
        0 => "clear",
        1 => "mainly clear",
        2 => "partly cloudy",
        3 => "overcast",
        45 | 48 => "foggy",
        51 | 53 | 55 | 56 | 57 => "drizzling",
        61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => "rainy",
        71 | 73 | 75 | 77 | 85 | 86 => "snowy",
        95 | 96 | 99 => "stormy",
        _ => "unsettled",
    }
}

async fn fetch_weather(city: &str) -> Result<serde_json::Value, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|error| format!("Could not start weather request: {error}"))?;
    let geo = client
        .get("https://geocoding-api.open-meteo.com/v1/search")
        .query(&[("name", city), ("count", "1")])
        .send()
        .await
        .map_err(|error| format!("Weather lookup failed: {error}"))?;
    let geo_body = geo
        .json::<serde_json::Value>()
        .await
        .map_err(|error| format!("Could not read weather location: {error}"))?;
    let place = geo_body
        .pointer("/results/0")
        .ok_or_else(|| format!("I couldn't find a city named {city}."))?;
    let latitude = place
        .get("latitude")
        .and_then(|value| value.as_f64())
        .ok_or_else(|| "Weather location had no latitude.".to_string())?;
    let longitude = place
        .get("longitude")
        .and_then(|value| value.as_f64())
        .ok_or_else(|| "Weather location had no longitude.".to_string())?;
    let resolved = place.get("name").and_then(|value| value.as_str()).unwrap_or(city);
    let forecast = client
        .get("https://api.open-meteo.com/v1/forecast")
        .query(&[
            ("latitude", latitude.to_string()),
            ("longitude", longitude.to_string()),
            ("current", "temperature_2m,weather_code".to_string()),
            ("timezone", "auto".to_string()),
        ])
        .send()
        .await
        .map_err(|error| format!("Weather forecast failed: {error}"))?;
    let forecast_body = forecast
        .json::<serde_json::Value>()
        .await
        .map_err(|error| format!("Could not read the forecast: {error}"))?;
    let temperature = forecast_body
        .pointer("/current/temperature_2m")
        .and_then(|value| value.as_f64())
        .ok_or_else(|| "Forecast did not include a temperature.".to_string())?;
    let code = forecast_body
        .pointer("/current/weather_code")
        .and_then(|value| value.as_i64())
        .unwrap_or(-1);
    let summary = weather_phrase(code);
    Ok(serde_json::json!({
        "city": resolved,
        "summary": summary,
        "temperature_c": temperature
    }))
}

fn local_midnight(day_offset: i64) -> SystemTime {
    let day = Local::now().date_naive() + Duration::days(day_offset);
    let midnight = day.and_time(NaiveTime::MIN);
    Local
        .from_local_datetime(&midnight)
        .single()
        .map(SystemTime::from)
        .unwrap_or_else(SystemTime::now)
}

pub async fn build_daily_briefing(window: &str) -> Result<serde_json::Value, String> {
    let now = Local::now();
    let (since, until, window_label) = if window == "yesterday" {
        (local_midnight(-1), Some(local_midnight(0)), "yesterday")
    } else {
        (local_midnight(0), None, "today")
    };
    let mut files = walk_libraries(None, Some(since), 40);
    if let Some(until) = until {
        files.retain(|item| item.modified.is_some_and(|modified| modified < until));
    }
    files.truncate(8);
    let timeline: Vec<_> = files
        .iter()
        .map(|item| {
            serde_json::json!({
                "label": item.path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default(),
                "detail": item.label,
                "when": stamp(item.modified),
                "source": "File timestamp on this PC"
            })
        })
        .collect();

    let city = saved_city();
    let (weather, weather_note) = if let Some(city) = city.clone() {
        match fetch_weather(&city).await {
            Ok(weather) => (Some(weather), None),
            Err(error) => (None, Some(error)),
        }
    } else {
        (None, Some("Set a city if you want weather in the briefing.".to_string()))
    };

    let headline = friendly_time(now);
    let mut spoken = format!("It's {headline}.");
    if let Some(weather) = &weather {
        let summary = weather.get("summary").and_then(|value| value.as_str()).unwrap_or("unknown");
        let place = weather.get("city").and_then(|value| value.as_str()).unwrap_or("your city");
        let temperature = weather.get("temperature_c").and_then(|value| value.as_f64()).unwrap_or(0.0);
        spoken.push_str(&format!(
            " The weather in {place} is {summary}, about {:.0} degrees Celsius.",
            temperature
        ));
    }
    if timeline.is_empty() {
        spoken.push_str(&format!(" I don't see personal files changed {window_label}."));
    } else {
        spoken.push_str(&format!(
            " {} personal files changed {window_label}. The newest is {}.",
            timeline.len(),
            timeline[0].get("label").and_then(|value| value.as_str()).unwrap_or("a file")
        ));
    }
    spoken.push_str(" Gmail and calendar are not connected, and WhatsApp is not available, so this is only your clock, weather, and file timestamps. I can't see what happened while the PC was off.");

    Ok(serde_json::json!({
        "spoken": spoken,
        "generated_at": now.to_rfc3339(),
        "window": window_label,
        "headline": headline,
        "city": city,
        "weather": weather,
        "weather_note": weather_note,
        "timeline": timeline,
        "scope_note": "File times come from timestamps stored on this PC. Veylo did not watch these events live, and it cannot see anything from while the computer was shut down.",
        "accounts": [
            {
                "name": "Gmail",
                "status": "Not connected",
                "detail": "Mail summaries need you to connect Google with official sign-in. Veylo will not guess what is in your inbox."
            },
            {
                "name": "Calendar",
                "status": "Not connected",
                "detail": "No calendar account is linked, so meetings are not included."
            },
            {
                "name": "WhatsApp",
                "status": "Unavailable",
                "detail": "Windows does not give Veylo a supported way to read WhatsApp chats."
            }
        ]
    }))
}

#[tauri::command]
pub async fn daily_briefing(window: Option<String>) -> Result<serde_json::Value, String> {
    let window = window.unwrap_or_else(|| "today".to_string());
    let window = if window == "yesterday" { "yesterday" } else { "today" };
    build_daily_briefing(window).await
}
