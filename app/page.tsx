"use client";

import { invoke } from "@tauri-apps/api/core";
import { ChevronDown, VolumeX } from "lucide-react";
import { AnimatePresence, motion } from "framer-motion";
import { useEffect, useRef, useState } from "react";
import { CommandBar } from "@/components/CommandBar";
import { QuickActions } from "@/components/QuickActions";
import { OrbState, VoiceOrb } from "@/components/VoiceOrb";
import { speak, startListening, stopSpeaking } from "@/lib/voice";

type Message = {
  role: "user" | "assistant";
  text: string;
  toolUsed?: string | null;
};

type HistoryRecord = {
  timestamp: string;
  prompt: string;
  reply: string;
  tool_used: string | null;
};

export default function Home() {
  const [command, setCommand] = useState("");
  const [messages, setMessages] = useState<Message[]>([]);
  const [orbState, setOrbState] = useState<OrbState>("idle");
  const [isListening, setIsListening] = useState(false);
  const [isProcessing, setIsProcessing] = useState(false);
  const [transcriptOpen, setTranscriptOpen] = useState(true);
  const [activeTab, setActiveTab] = useState<"hud" | "history">("hud");
  const [history, setHistory] = useState<HistoryRecord[]>([]);
  const listeningStopRef = useRef<(() => void) | null>(null);
  const voiceTranscriptRef = useRef("");
  const isListeningRef = useRef(false);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    invoke<HistoryRecord[]>("get_task_history")
      .then(setHistory)
      .catch(() => undefined);
  }, []);

  const rememberTask = (prompt: string, reply: string, toolUsed: string | null) => {
    const record: HistoryRecord = {
      timestamp: new Date().toISOString(),
      prompt,
      reply,
      tool_used: toolUsed,
    };
    setHistory((current) => [record, ...current].slice(0, 100));
    if ("__TAURI_INTERNALS__" in window) {
      void invoke("record_task", { prompt, reply, tool_used: toolUsed }).catch(() => undefined);
    }
  };

  const deleteDesktopIntent = (prompt: string) => {
    const lower = prompt.toLowerCase();
    const deleteIndex = ["delete", "remove"].map((word) => lower.indexOf(word)).find((index) => index >= 0);
    if (deleteIndex === undefined) return null;
    let remainder = prompt
      .slice(deleteIndex + (lower.slice(deleteIndex).startsWith("delete") ? "delete".length : "remove".length))
      .trim();
    for (const location of [" from the desktop", " on my desktop", " on the desktop", " on desktop", " from my desktop", " from desktop"]) {
      const locationIndex = remainder.toLowerCase().indexOf(location);
      if (locationIndex >= 0) {
        remainder = remainder.slice(0, locationIndex).trim();
        break;
      }
    }
    remainder = remainder
      .replace(/^(the|a|an)\s+/i, "")
      .replace(/^folder\s+(called|named)\s+/i, "")
      .replace(/^file\s+(called|named)\s+/i, "")
      .replace(/^called\s+/i, "")
      .replace(/^named\s+/i, "")
      .replace(/\s+(folder|file)$/i, "")
      .trim();
    return remainder || null;
  };

  const sendCommand = async (text: string) => {
    const clean = text.trim();
    if (!clean || isProcessing) return;

    setCommand("");
    setMessages((current) => [...current, { role: "user", text: clean }]);
    setIsProcessing(true);
    setOrbState("thinking");
    setTranscriptOpen(true);

    const deleteName = deleteDesktopIntent(clean);
    if (deleteName) {
      try {
        try {
          await invoke<string>("delete_desktop_entry", {
            name: deleteName,
            parent: null,
            confirmed: false,
          });
        } catch (error) {
          const detail = error instanceof Error ? error.message : String(error);
          if (!detail.includes("CONFIRMATION_REQUIRED")) throw error;
          if (!window.confirm(detail.replace(/^.*CONFIRMATION_REQUIRED:/, "Confirm deletion: "))) {
            const reply = "Cancelled.";
            setMessages((current) => [
              ...current,
              { role: "assistant", text: reply, toolUsed: "delete_desktop_entry" },
            ]);
            rememberTask(clean, reply, "delete_desktop_entry");
            setOrbState("idle");
            setIsProcessing(false);
            return;
          }
          await invoke<string>("delete_desktop_entry", {
            name: deleteName,
            parent: null,
            confirmed: true,
          });
        }
        const reply = "Done.";
        setMessages((current) => [
          ...current,
          { role: "assistant", text: reply, toolUsed: "delete_desktop_entry" },
        ]);
        rememberTask(clean, reply, "delete_desktop_entry");
        speak(reply, () => setOrbState("speaking"), () => setOrbState("idle"));
      } catch (error) {
        const detail = error instanceof Error ? error.message : String(error);
        setMessages((current) => [
          ...current,
          { role: "assistant", text: `Delete failed: ${detail}`, toolUsed: "delete_desktop_entry" },
        ]);
        setOrbState("idle");
      } finally {
        setIsProcessing(false);
      }
      return;
    }

    try {
      const response = await invoke<{ reply: string; tool_used: string | null; result: unknown }>(
        "ask_veylo",
        { prompt: clean },
      );
      const reply = response.reply.trim() || "Veylo returned an empty response.";
      setMessages((current) => [
        ...current,
        { role: "assistant", text: reply, toolUsed: response.tool_used },
      ]);
      rememberTask(clean, reply, response.tool_used);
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
      rememberTask(clean, `Veylo couldn't complete that request: ${detail}`, null);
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

  const handleQuickAction = async (prompt: string) => {
    if (prompt === "Open Chrome") {
      await sendCommand(prompt);
      return;
    }

    if (prompt === "Search my files") {
      await sendCommand(prompt);
      return;
    }

    await sendCommand(prompt);
  };

  return (
    <main className="flex min-h-screen w-full flex-col items-stretch bg-zinc-950 text-zinc-100">
      <header className="flex h-16 items-center justify-between border-b border-white/5 px-6">
        <h1 className="text-xs font-medium tracking-[0.32em] text-zinc-300">VEYLO AI</h1>
        <nav className="flex gap-1 rounded-xl border border-white/10 bg-zinc-900/70 p-1">
          {(["hud", "history"] as const).map((tab) => (
            <button
              key={tab}
              type="button"
              onClick={() => setActiveTab(tab)}
              className={`rounded-lg px-3 py-1.5 text-xs capitalize ${
                activeTab === tab ? "bg-zinc-100 text-zinc-950" : "text-zinc-400"
              }`}
            >
              {tab}
            </button>
          ))}
        </nav>
      </header>

      {activeTab === "history" ? (
        <section className="flex-1 overflow-y-auto px-6 py-8">
          <div className="mx-auto w-full max-w-xl space-y-3">
            <h2 className="text-sm font-medium text-zinc-300">Recent tasks</h2>
            {history.length === 0 ? (
              <p className="rounded-2xl border border-white/10 p-4 text-sm text-zinc-500">
                No recorded tasks yet.
              </p>
            ) : (
              history.map((record, index) => (
                <article
                  key={`${record.timestamp}-${index}`}
                  className="rounded-2xl border border-white/10 bg-zinc-900/60 p-4"
                >
                  <div className="mb-2 flex items-center justify-between gap-3 text-[10px] uppercase tracking-wider text-zinc-600">
                    <span>{record.tool_used ? `Tool: ${record.tool_used}` : "Chat"}</span>
                    <time>{record.timestamp}</time>
                  </div>
                  <p className="text-sm text-zinc-200">{record.prompt}</p>
                  <p className="mt-2 text-sm text-zinc-400">{record.reply}</p>
                </article>
              ))
            )}
          </div>
        </section>
      ) : (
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
                      {message.role === "assistant" && message.toolUsed && (
                        <span className="mr-2 rounded-full border border-white/10 px-2 py-0.5 text-[9px] uppercase text-zinc-500">
                          tool: {message.toolUsed}
                        </span>
                      )}
                      {message.text}
                    </p>
                  ))}
                </div>
              )}
            </motion.div>
          )}
        </AnimatePresence>
      </section>
      )}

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
