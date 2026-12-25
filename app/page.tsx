"use client";

import { invoke } from "@tauri-apps/api/core";
import { Menu, MessageSquarePlus, VolumeX } from "lucide-react";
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
  const [history, setHistory] = useState<HistoryRecord[]>([]);
  const [sidebarOpen, setSidebarOpen] = useState(true);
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

  const systemActionIntent = (prompt: string): string | null => {
    const lower = prompt.toLowerCase();
    if (lower.includes("shut down") || lower.includes("shutdown")) return "shutdown";
    if (lower.includes("restart") || lower.includes("reboot")) return "restart";
    if (lower.includes("sleep") || lower.includes("go to sleep")) return "sleep";
    if (lower.includes("dnd") || lower.includes("do not disturb") || lower.includes("focus assist")) return "dnd";
    if (lower.includes("hotspot")) return "hotspot";
    if (lower.includes("wifi") && (lower.includes("scan") || lower.includes("network") || lower.includes("available"))) return "wifi_scan";
    if (lower.includes("wifi") || lower.includes("wi-fi")) return "wifi";
    if (
      (lower.includes("update") || lower.includes("check")) &&
      (lower.includes("store") || lower.includes("microsoft app"))
    ) return "store_updates";
    return null;
  };

  const sendCommand = async (text: string) => {
    const clean = text.trim();
    if (!clean || isProcessing) return;

    setCommand("");
    setMessages((current) => [...current, { role: "user", text: clean }]);
    setIsProcessing(true);
    setOrbState("thinking");

    const systemAction = systemActionIntent(clean);
    if (systemAction) {
      const needsConfirmation = ["shutdown", "restart", "sleep"].includes(systemAction);
      if (needsConfirmation && !window.confirm(`Veylo wants to ${systemAction} this PC. Continue?`)) {
        const reply = "Cancelled.";
        setMessages((current) => [...current, { role: "assistant", text: reply, toolUsed: "run_system_action" }]);
        rememberTask(clean, reply, "run_system_action");
        setOrbState("idle");
        setIsProcessing(false);
        return;
      }
      try {
        const result = await invoke<{ reply: string; output?: string }>("run_system_action", {
          action: systemAction,
          confirmed: !needsConfirmation || true,
        });
        const reply = systemAction === "wifi_scan"
          ? (result.output?.trim() || "No Wi-Fi scan output was returned.")
          : (result.reply || "Done.");
        setMessages((current) => [
          ...current,
          { role: "assistant", text: reply, toolUsed: "run_system_action" },
        ]);
        rememberTask(clean, reply, "run_system_action");
        speak(reply, () => setOrbState("speaking"), () => setOrbState("idle"));
      } catch (error) {
        const detail = error instanceof Error ? error.message : String(error);
        setMessages((current) => [
          ...current,
          { role: "assistant", text: `System action failed: ${detail}`, toolUsed: "run_system_action" },
        ]);
        setOrbState("idle");
      } finally {
        setIsProcessing(false);
      }
      return;
    }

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

  const startNewChat = () => {
    setMessages([]);
    setCommand("");
    setOrbState("idle");
  };

  const openHistoryRecord = (record: HistoryRecord) => {
    setMessages([
      { role: "user", text: record.prompt },
      { role: "assistant", text: record.reply, toolUsed: record.tool_used },
    ]);
  };

  return (
    <main className="flex min-h-screen bg-zinc-950 text-zinc-100">
      <AnimatePresence initial={false}>
        {sidebarOpen && (
          <motion.aside
            initial={{ opacity: 0, x: -24 }}
            animate={{ opacity: 1, x: 0 }}
            exit={{ opacity: 0, x: -24 }}
            transition={{ duration: 0.18, ease: "easeOut" }}
            className="flex w-72 shrink-0 flex-col border-r border-white/5 bg-zinc-900/60 p-3"
          >
            <button
              type="button"
              onClick={startNewChat}
              className="flex items-center gap-2 rounded-xl border border-white/10 px-3 py-3 text-sm text-zinc-200 transition-colors hover:bg-white/5"
            >
              <MessageSquarePlus size={17} />
              New chat
            </button>
            <div className="mt-5 flex-1 overflow-y-auto">
              <p className="mb-2 px-2 text-[10px] font-medium uppercase tracking-[0.18em] text-zinc-600">
                Recent
              </p>
              {history.length === 0 ? (
                <p className="px-2 py-3 text-sm text-zinc-600">No history yet</p>
              ) : (
                history.map((record, index) => (
                  <button
                    key={`${record.timestamp}-${index}`}
                    type="button"
                    onClick={() => openHistoryRecord(record)}
                    className="mb-1 w-full truncate rounded-lg px-3 py-2 text-left text-sm text-zinc-400 transition-colors hover:bg-white/5 hover:text-zinc-100"
                  >
                    {record.prompt}
                  </button>
                ))
              )}
            </div>
          </motion.aside>
        )}
      </AnimatePresence>

      <section className="flex min-w-0 flex-1 flex-col">
        <header className="flex h-14 shrink-0 items-center gap-3 border-b border-white/5 px-4">
          <button
            type="button"
            onClick={() => setSidebarOpen((open) => !open)}
            className="flex h-9 w-9 items-center justify-center rounded-lg text-zinc-400 hover:bg-white/5"
            aria-label="Toggle sidebar"
          >
            <Menu size={18} />
          </button>
          <h1 className="text-sm font-medium text-zinc-300">Veylo</h1>
        </header>

        <div className="flex min-h-0 flex-1 flex-col">
          {messages.length === 0 ? (
            <div className="flex flex-1 flex-col items-center justify-center px-6 pb-8">
              <VoiceOrb state={orbState} />
              <h2 className="mt-3 text-xl font-medium text-zinc-200">What can I do for you?</h2>
            </div>
          ) : (
            <div className="mx-auto flex w-full max-w-3xl flex-1 flex-col gap-5 overflow-y-auto px-5 py-8">
              {messages.map((message, index) => (
                <motion.div
                  key={`${message.role}-${index}`}
                  initial={{ opacity: 0, y: 4 }}
                  animate={{ opacity: 1, y: 0 }}
                  transition={{ duration: 0.16, ease: "easeOut" }}
                  className={`flex ${message.role === "user" ? "justify-end" : "justify-start"}`}
                >
                  <div
                    className={`max-w-[85%] rounded-2xl px-4 py-3 text-sm leading-6 ${
                      message.role === "user"
                        ? "bg-zinc-800 text-zinc-100"
                        : "border border-white/5 bg-zinc-900/50 text-zinc-300"
                    }`}
                  >
                    {message.role === "assistant" && message.toolUsed && (
                      <span className="mb-2 block text-[9px] uppercase tracking-wider text-zinc-600">
                        Tool: {message.toolUsed}
                      </span>
                    )}
                    {message.text}
                  </div>
                </motion.div>
              ))}
              {isProcessing && (
                <motion.div
                  initial={{ opacity: 0 }}
                  animate={{ opacity: 1 }}
                  className="flex justify-start"
                  aria-label="Veylo is responding"
                >
                  <div className="flex gap-1 rounded-2xl border border-white/5 bg-zinc-900/50 px-4 py-3">
                    {[0, 1, 2].map((dot) => (
                      <motion.span
                        key={dot}
                        className="h-1.5 w-1.5 rounded-full bg-zinc-500"
                        animate={{ y: [0, -3, 0], opacity: [0.45, 1, 0.45] }}
                        transition={{
                          duration: 0.7,
                          repeat: Infinity,
                          delay: dot * 0.12,
                          ease: "easeInOut",
                        }}
                      />
                    ))}
                  </div>
                </motion.div>
              )}
            </div>
          )}

          <footer className="flex shrink-0 flex-col items-center gap-3 px-4 pb-5">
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
        </div>
      </section>
    </main>
  );
}
