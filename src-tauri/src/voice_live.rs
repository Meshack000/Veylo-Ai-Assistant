use std::sync::{mpsc, Arc, atomic::{AtomicBool, Ordering}};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use futures_util::{SinkExt, StreamExt};
use tauri::Emitter;

pub fn start(app: tauri::AppHandle, api_key: String) -> Result<String, String> {
    let running = Arc::new(AtomicBool::new(true));
    let running_capture = running.clone();

    std::thread::spawn(move || {
        if let Err(error) = run(app, api_key, running_capture) {
            eprintln!("Veylo voice live session stopped: {error}");
        }
    });

    Ok("Native voice session started".to_string())
}

fn run(app: tauri::AppHandle, api_key: String, running: Arc<AtomicBool>) -> Result<(), String> {
    let host = cpal::default_host();
    let device = host.default_input_device()
        .ok_or_else(|| "No default microphone was found".to_string())?;
    let config = device.default_input_config()
        .map_err(|error| format!("Could not read microphone configuration: {error}"))?;
    let source_rate = config.sample_rate().0;
    let channels = config.channels();
    let stream_config: cpal::StreamConfig = config.clone().into();

    let (audio_tx, audio_rx) = mpsc::channel::<Vec<i16>>();
    let error_tx = audio_tx.clone();
    let stream = device.build_input_stream(
        &stream_config,
        move |data: &[f32], _| {
            if data.is_empty() {
                return;
            }
            let source_rate = source_rate as f32;
            let channels = channels.max(1) as usize;
            let ratio = source_rate / 16000.0;
            let mut output = Vec::new();
            let mut position = 0.0f32;
            while position < data.len() as f32 {
                let frame = position as usize / channels;
                let base = frame * channels;
                if base >= data.len() {
                    break;
                }
                let mut sum = 0.0f32;
                for channel in 0..channels {
                    if let Some(sample) = data.get(base + channel) {
                        sum += *sample;
                    }
                }
                let sample = (sum / channels as f32).clamp(-1.0, 1.0);
                output.push((sample * i16::MAX as f32) as i16);
                position += ratio.max(1.0) * channels as f32;
            }
            let _ = audio_tx.send(output);
        },
        move |error| {
            let _ = error_tx.send(Vec::new());
            eprintln!("Microphone stream error: {error}");
        },
        None,
    ).map_err(|error| format!("Could not start microphone stream: {error}"))?;
    stream.play().map_err(|error| format!("Could not play microphone stream: {error}"))?;

    let runtime = tokio::runtime::Runtime::new()
        .map_err(|error| format!("Could not start voice runtime: {error}"))?;
    runtime.block_on(async move {
        let url = format!(
            "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent?key={api_key}"
        );
        let (mut websocket, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|error| format!("Could not connect to Gemini Live: {error}"))?;

        let setup = serde_json::json!({
            "setup": {
                "model": "models/gemini-live-1",
                "generationConfig": {"responseModalities": ["AUDIO"]},
                "outputAudioTranscription": {},
                "inputAudioTranscription": {},
                "systemInstruction": {
                    "parts": [{"text": "You are Veylo, a helpful hands-free desktop assistant. Listen continuously. Only respond after the user says 'Veylo' or 'Hey Veylo'. After the wake word, answer the user's request. Keep responses concise and natural."}]
                }
            }
        });
        websocket.send(tokio_tungstenite::tungstenite::Message::Text(setup.to_string().into()))
            .await
            .map_err(|error| format!("Could not configure Gemini Live: {error}"))?;

        let (mut sink, mut source) = websocket.split();

        let (tokio_audio_tx, mut tokio_audio_rx) =
            tokio::sync::mpsc::unbounded_channel::<Vec<i16>>();
        let forward = std::thread::spawn(move || {
            while let Ok(chunk) = audio_rx.recv() {
                if !running.load(Ordering::SeqCst) {
                    break;
                }
                if !chunk.is_empty() && tokio_audio_tx.send(chunk).is_ok() == false {
                    break;
                }
            }
        });

        let send_task = async move {
            use base64::{Engine as _, engine::general_purpose::STANDARD};
            while let Some(chunk) = tokio_audio_rx.recv().await {
                let mut bytes = Vec::with_capacity(chunk.len() * 2);
                for sample in chunk {
                    bytes.extend_from_slice(&sample.to_le_bytes());
                }
                let message = serde_json::json!({
                    "realtimeInput": {
                        "audio": {
                            "data": STANDARD.encode(bytes),
                            "mimeType": "audio/pcm;rate=16000"
                        }
                    }
                });
                if sink.send(tokio_tungstenite::tungstenite::Message::Text(message.to_string().into())).await.is_err() {
                    break;
                }
            }
        };

        let app_read = app.clone();
        let receive_task = async move {
            while let Some(message) = source.next().await {
                let Ok(message) = message else { break };
                if !message.is_text() {
                    continue;
                }
                let text = message.to_text().unwrap_or_default();
                let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
                    continue;
                };
                if let Some(transcript) = value.pointer("/serverContent/inputTranscription/text")
                    .and_then(serde_json::Value::as_str)
                {
                    let _ = app_read.emit("veylo-live-user-transcript", transcript);
                }
                if let Some(transcript) = value.pointer("/serverContent/outputTranscription/text")
                    .and_then(serde_json::Value::as_str)
                {
                    let _ = app_read.emit("veylo-live-model-transcript", transcript);
                }
                if let Some(data) = value.pointer("/serverContent/modelTurn/parts/0/inlineData/data")
                    .and_then(serde_json::Value::as_str)
                {
                    let _ = app_read.emit("veylo-live-audio", data);
                }
            }
        };

        tokio::join!(send_task, receive_task);
        let _ = forward.join();
        Ok::<(), String>(())
    })
}
