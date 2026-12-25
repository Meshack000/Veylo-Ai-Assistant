"use client";

import { invoke } from "@tauri-apps/api/core";
import { ChevronDown, VolumeX } from "lucide-react";
import { AnimatePresence, motion } from "framer-motion";
import { useRef, useState } from "react";
import { CommandBar } from "@/components/CommandBar";
import { QuickActions } from "@/components/QuickActions";
import { OrbState, VoiceOrb } from "@/components/VoiceOrb";
import { speak, startListening, stopSpeaking } from "@/lib/voice";

type Message = {
  role: "user" | "assistant";
  text: string;
};

export default function Home() {
  const [command, setCommand] = useState("");
  const [messages, setMessages] = useState<Message[]>([]);
  const [orbState, setOrbState] = useState<OrbState>("idle");
  const [isListening, setIsListening] = useState(false);
  const [isProcessing, setIsProcessing] = useState(false);
  const [transcriptOpen, setTranscriptOpen] = useState(true);
  const [shellCommand, setShellCommand] = useState("");
  const [shellOutput, setShellOutput] = useState("");
  const listeningStopRef = useRef<(() => void) | null>(null);
  const voiceTranscriptRef = useRef("");
  const isListeningRef = useRef(false);

  const sendCommand = async (text: string) => {
    const clean = text.trim();
    if (!clean || isProcessing) return;

    setCommand("");
    setMessages((current) => [...current, { role: "user", text: clean }]);
    setIsProcessing(true);
    setOrbState("thinking");
    setTranscriptOpen(true);

    try {
      const response = await invoke<string>("ask_veylo", { prompt: clean });
      const reply = response.trim() || "Veylo returned an empty response.";
      setMessages((current) => [
        ...current,
        { role: "assistant", text: reply },
      ]);
      speak(
        reply,
        () => setOrbState("speaking"),
        () => setOrbState("idle"),
      );
    } catch (error) {
      const detail = error instanceof Error ? error.message : String(error);
      setMessages((current) => [
        ...current,
        { role: "assistant", text: `Veylo couldn't complete that request: ${detail}` },
      ]);
      setOrbState("idle");
    } finally {
      setIsProcessing(false);
    }
  };

  const toggleMic = () => {
    if (isProcessing) return;
    if (isListeningRef.current) {
      listeningStopRef.current?.();
      isListeningRef.current = false;
      setIsListening(false);
      setOrbState("idle");
      return;
    }

    voiceTranscriptRef.current = "";
    setCommand("");
    setOrbState("listening");
    isListeningRef.current = true;
    setIsListening(true);
    listeningStopRef.current = startListening(
      (transcript) => {
        voiceTranscriptRef.current = [voiceTranscriptRef.current, transcript].filter(Boolean).join(" ").trim();
        setCommand(voiceTranscriptRef.current);
      },
      () => {
        isListeningRef.current = false;
        setIsListening(false);
        if (voiceTranscriptRef.current.trim()) {
          const transcript = voiceTranscriptRef.current;
          voiceTranscriptRef.current = "";
          void sendCommand(transcript);
        } else {
          setOrbState("idle");
        }
      },
      (error) => {
        isListeningRef.current = false;
        setIsListening(false);
        setOrbState("idle");
        setMessages((current) => [
          ...current,
          { role: "assistant", text: `Microphone unavailable: ${error}` },
        ]);
      },
    );
  };

  const muteSpeaking = () => {
    stopSpeaking();
    setOrbState("idle");
  };

  const runShell = async (confirmed = false) => {
    const command = shellCommand.trim();
    if (!command) return;
    try {
      const result = await invoke<{ exitCode: number | null; stdout: string; stderr: string }>(
        "run_shell",
        { command, confirmed },
      );
      setShellOutput(
        [result.stdout, result.stderr].filter(Boolean).join("\n") ||
          `Command exited with code ${result.exitCode ?? "unknown"}.`,
      );
    } catch (error) {
      const detail = error instanceof Error ? error.message : String(error);
      if (detail.startsWith("CONFIRMATION_REQUIRED:") && window.confirm(detail.slice("CONFIRMATION_REQUIRED:".length))) {
        await runShell(true);
        return;
      }
      setShellOutput(detail);
    }
  };

  const handleQuickAction = async (prompt: string) => {
    if (prompt === "Open Chrome") {
      if (!("__TAURI_INTERNALS__" in window)) {
        setMessages((current) => [
          ...current,
          { role: "assistant", text: "Open Chrome is available when Veylo runs inside Tauri." },
        ]);
        return;
      }
      try {
        await invoke<string>("open_allowlisted_app", { app: "chrome" });
      } catch (error) {
        const detail = error instanceof Error ? error.message : String(error);
        setMessages((current) => [
          ...current,
          { role: "assistant", text: `Could not open Chrome: ${detail}` },
        ]);
      }
      return;
    }

    if (prompt === "Search my files") {
      if (!("__TAURI_INTERNALS__" in window)) {
        setMessages((current) => [
          ...current,
          { role: "assistant", text: "Folder listing is available when Veylo runs inside Tauri." },
        ]);
        return;
      }
      try {
        const names = await invoke<string[]>("list_folder_names", { folder: "downloads" });
        setMessages((current) => [
          ...current,
          {
            role: "assistant",
            text: names.length
              ? `Downloads entries: ${names.join(", ")}`
              : "Downloads is empty.",
          },
        ]);
      } catch (error) {
        const detail = error instanceof Error ? error.message : String(error);
        setMessages((current) => [
          ...current,
          { role: "assistant", text: `Could not list Downloads: ${detail}` },
        ]);
      }
      return;
    }

    await sendCommand(prompt);
  };

  return (
    <main className="flex min-h-screen w-full flex-col items-stretch bg-zinc-950 text-zinc-100">
      <header className="flex h-16 items-center justify-center border-b border-white/5 px-6">
        <h1 className="text-xs font-medium tracking-[0.32em] text-zinc-300">VEYLO AI</h1>
      </header>

      <section className="flex flex-1 flex-col items-center justify-center gap-5 overflow-visible px-6 py-8">
        <VoiceOrb state={orbState} />

        <AnimatePresence>
          {messages.length > 0 && (
            <motion.div
              initial={{ opacity: 0, y: 8 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: 8 }}
              className="w-full max-w-xl overflow-hidden rounded-2xl border border-white/10 bg-zinc-900/50 backdrop-blur-md"
            >
              <button
                type="button"
                onClick={() => setTranscriptOpen((open) => !open)}
                className="flex w-full items-center justify-between px-4 py-3 text-left text-xs text-zinc-400"
                aria-expanded={transcriptOpen}
              >
                Transcript
                <ChevronDown
                  size={15}
                  className={`transition-transform ${transcriptOpen ? "rotate-180" : ""}`}
                />
              </button>
              {transcriptOpen && (
                <div className="max-h-40 space-y-2 overflow-y-auto border-t border-white/5 px-4 py-3">
                  {messages.map((message, index) => (
                    <p
                      key={`${message.role}-${index}`}
                      className={`text-sm ${message.role === "user" ? "text-zinc-100" : "text-zinc-400"}`}
                    >
                      <span className="mr-2 text-[10px] uppercase tracking-wider text-zinc-600">
                        {message.role === "user" ? "You" : "Veylo"}
                      </span>
                      {message.text}
                    </p>
                  ))}
                </div>
              )}
            </motion.div>
          )}
        </AnimatePresence>
      </section>

      <footer className="flex w-full flex-col items-center gap-3 px-4 pb-5">
        <QuickActions onAction={handleQuickAction} />
        {orbState === "speaking" && (
          <button
            type="button"
            onClick={muteSpeaking}
            className="flex items-center gap-2 rounded-full border border-white/10 bg-zinc-900/80 px-3 py-2 text-xs text-zinc-300"
          >
            <VolumeX size={14} />
            Stop Speaking
          </button>
        )}
        <details className="w-full max-w-xl rounded-2xl border border-white/10 bg-zinc-900/70 p-3 text-xs text-zinc-300">
          <summary className="cursor-pointer">PC Shell Actions</summary>
          <div className="mt-3 flex gap-2">
            <input
              value={shellCommand}
              onChange={(event) => setShellCommand(event.target.value)}
              placeholder="Enter a Windows command..."
              className="min-w-0 flex-1 rounded-xl border border-white/10 bg-black/30 px-3 py-2 outline-none"
            />
            <button
              type="button"
              onClick={() => void runShell()}
              className="rounded-xl bg-zinc-100 px-3 py-2 text-zinc-950"
            >
              Run
            </button>
          </div>
          {shellOutput && (
            <pre className="mt-3 max-h-32 overflow-auto whitespace-pre-wrap rounded-xl bg-black/40 p-3 text-zinc-400">
              {shellOutput}
            </pre>
          )}
        </details>
        <div className="w-full">
          <CommandBar
            value={command}
            onChange={setCommand}
            onSubmit={() => sendCommand(command)}
            isListening={isListening}
            onToggleMic={toggleMic}
            disabled={isProcessing}
          />
        </div>
      </footer>
    </main>
  );
}
