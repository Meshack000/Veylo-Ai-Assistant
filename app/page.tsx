"use client";

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { Menu, MessageSquarePlus, VolumeX } from "lucide-react";
import { AnimatePresence, motion } from "framer-motion";
import { useEffect, useRef, useState } from "react";
import { CommandBar } from "@/components/CommandBar";
import { QuickActions } from "@/components/QuickActions";
import { OrbState, VoiceOrb } from "@/components/VoiceOrb";
import { isSpeechRecognitionSupported, speak, startListening, stopSpeaking } from "@/lib/voice";

type Message = {
  role: "user" | "assistant";
  text: string;
  toolUsed?: string | null;
};

type Chat = {
  id: string;
  title: string;
  updatedAt: string;
  messages: Message[];
};

type AppProposal = {
  app: string;
  winget_id: string | null;
  official_source: string | null;
  summary: string;
  confidence: number;
  can_open: boolean;
};

export default function Home() {
  const [command, setCommand] = useState("");
  const [messages, setMessages] = useState<Message[]>([]);
  const [orbState, setOrbState] = useState<OrbState>("idle");
  const [isListening, setIsListening] = useState(false);
  const [isProcessing, setIsProcessing] = useState(false);
  const [chats, setChats] = useState<Chat[]>([]);
  const [activeChatId, setActiveChatId] = useState("");
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [appProposal, setAppProposal] = useState<AppProposal | null>(null);
  const [voiceEnabled, setVoiceEnabled] = useState(true);
  const [interimTranscript, setInterimTranscript] = useState("");
  const listeningStopRef = useRef<(() => void) | null>(null);
  const voiceTranscriptRef = useRef("");
  const isListeningRef = useRef(false);
  const wakeListeningRef = useRef(false);
  const wakeStopRef = useRef<(() => void) | null>(null);
  const waitingForCommandRef = useRef(false);
  const sendCommandRef = useRef<(text: string) => Promise<void>>(async () => undefined);
  const isProcessingRef = useRef(false);
  const voiceEnabledRef = useRef(true);
  const wakeCycleTimerRef = useRef<number | null>(null);
  const nativeVoiceStartedRef = useRef(false);
  const audioContextRef = useRef<AudioContext | null>(null);
  const audioIdleTimerRef = useRef<number | null>(null);

  const playLivePcm = (base64: string) => {
    try {
      const binary = atob(base64);
      const bytes = new Uint8Array(binary.length);
      for (let index = 0; index < binary.length; index += 1) {
        bytes[index] = binary.charCodeAt(index);
      }
      const context = audioContextRef.current ?? new AudioContext();
      audioContextRef.current = context;
      if (context.state === "suspended") void context.resume();

      const pcm = new Int16Array(bytes.buffer);
      const buffer = context.createBuffer(1, pcm.length, 24000);
      const channel = buffer.getChannelData(0);
      for (let index = 0; index < pcm.length; index += 1) {
        channel[index] = pcm[index] / 32768;
      }
      const source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(context.destination);
      setOrbState("speaking");
      source.start();
      source.onended = () => {
        if (audioIdleTimerRef.current !== null) window.clearTimeout(audioIdleTimerRef.current);
        audioIdleTimerRef.current = window.setTimeout(() => setOrbState("idle"), 250);
      };
    } catch {
      // Ignore malformed/native audio chunks; the text transcript remains available.
    }
  };

  useEffect(() => {
    let unlisteners: UnlistenFn[] = [];
    let cancelled = false;

    const setup = async () => {
      unlisteners.push(
        await listen<string>("veylo-live-user-transcript", (event) => {
          const transcript = event.payload.trim();
          if (transcript) setInterimTranscript(transcript);
        }),
      );
      unlisteners.push(
        await listen<string>("veylo-live-model-transcript", (event) => {
          const transcript = event.payload.trim();
          if (transcript) {
            setMessages((current) => [...current, { role: "assistant", text: transcript }]);
          }
        }),
      );
      unlisteners.push(
        await listen<string>("veylo-live-audio", (event) => playLivePcm(event.payload)),
      );
      if (!cancelled && !nativeVoiceStartedRef.current) {
        nativeVoiceStartedRef.current = true;
        try {
          await invoke<string>("start_native_voice");
        } catch (error) {
          const detail = error instanceof Error ? error.message : String(error);
          setMessages((current) => [
            ...current,
            { role: "assistant", text: `Native voice unavailable: ${detail}` },
          ]);
        }
      }
    };
    void setup();

    return () => {
      cancelled = true;
      unlisteners.forEach((unlisten) => unlisten());
      if (audioIdleTimerRef.current !== null) window.clearTimeout(audioIdleTimerRef.current);
      void audioContextRef.current?.close();
    };
  }, []);

  useEffect(() => {
    try {
      const stored = localStorage.getItem("veylo-chats");
      if (stored) {
        const parsed = JSON.parse(stored) as Chat[];
        if (parsed.length > 0) {
          setChats(parsed);
          setActiveChatId(parsed[0].id);
          setMessages(parsed[0].messages);
          return;
        }
      }
    } catch {
      // Start with an empty chat if stored history is unavailable.
    }
    const id = crypto.randomUUID();
    const chat: Chat = { id, title: "New chat", updatedAt: new Date().toISOString(), messages: [] };
    setChats([chat]);
    setActiveChatId(id);
  }, []);

  const saveChats = (next: Chat[]) => {
    setChats(next);
    try {
      localStorage.setItem("veylo-chats", JSON.stringify(next));
    } catch {
      // The in-memory chat still remains usable if storage fails.
    }
  };

  const rememberTask = (prompt: string, reply: string, toolUsed: string | null) => {
    setChats((current) => {
      const next = current.map((chat) =>
        chat.id === activeChatId
          ? {
              ...chat,
              title: chat.title === "New chat" ? prompt.slice(0, 36) : chat.title,
              updatedAt: new Date().toISOString(),
              messages: [
                ...chat.messages,
                { role: "user" as const, text: prompt },
                { role: "assistant" as const, text: reply, toolUsed },
              ],
            }
          : chat,
      );
      try {
        localStorage.setItem("veylo-chats", JSON.stringify(next));
      } catch {
        // Ignore storage errors.
      }
      return next;
    });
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

    isProcessingRef.current = true;
    wakeListeningRef.current = false;
    wakeStopRef.current?.();
    setCommand("");
    setMessages((current) => [...current, { role: "user", text: clean }]);
    setIsProcessing(true);
    setOrbState("thinking");

    const openIntent = clean.match(/^(?:please\s+)?(?:can you\s+|could you\s+)?(?:open|launch|start)\s+(.+)$/i);
    if (openIntent) {
      const target = openIntent[1]
        .replace(/\b(?:for me|please)\b/gi, "")
        .replace(/[.!?]+$/, "")
        .trim();
      if (target) {
        try {
          const reply =
            /^(?:the\s+)?start(?:\s+menu)?$/i.test(target)
              ? await invoke<string>("open_app", { app: "start menu" })
              : await invoke<string>("open_app", { app: target });
          setMessages((current) => [
            ...current,
            { role: "assistant", text: reply, toolUsed: "open_app" },
          ]);
          rememberTask(clean, reply, "open_app");
          setOrbState("idle");
        } catch (error) {
          const detail = error instanceof Error ? error.message : String(error);
          try {
            const proposal = await invoke<AppProposal>("lookup_app", { app: target });
            setAppProposal(proposal);
            setMessages((current) => [
              ...current,
              {
                role: "assistant",
                text: proposal.summary || `I found a possible match for ${proposal.app}. Confirm installation to continue.`,
                toolUsed: "lookup_app",
              },
            ]);
          } catch {
            setMessages((current) => [
              ...current,
              { role: "assistant", text: `I couldn't open that: ${detail}`, toolUsed: "open_app" },
            ]);
          }
          setOrbState("idle");
        } finally {
          isProcessingRef.current = false;
          setIsProcessing(false);
          wakeListeningRef.current = true;
          wakeCycleTimerRef.current = window.setTimeout(startWakeListening, 500);
        }
        return;
      }
    }

    const lockIntent =
      /\block\b/.test(clean.toLowerCase()) &&
      (/\b(pc|computer|screen|workstation)\b/.test(clean.toLowerCase()) ||
        clean.toLowerCase().includes("lock"));
    if (lockIntent) {
      if (!window.confirm("Lock this PC now?")) {
        const reply = "Cancelled.";
        setMessages((current) => [
          ...current,
          { role: "assistant", text: reply, toolUsed: "lock_pc" },
        ]);
        rememberTask(clean, reply, "lock_pc");
        setOrbState("idle");
        setIsProcessing(false);
        return;
      }
      try {
        const reply = await invoke<string>("lock_pc");
        setMessages((current) => [
          ...current,
          { role: "assistant", text: reply, toolUsed: "lock_pc" },
        ]);
        rememberTask(clean, reply, "lock_pc");
      } catch (error) {
        const detail = error instanceof Error ? error.message : String(error);
        setMessages((current) => [
          ...current,
          { role: "assistant", text: `Lock failed: ${detail}`, toolUsed: "lock_pc" },
        ]);
      } finally {
        setOrbState("idle");
        setIsProcessing(false);
      }
      return;
    }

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
        if (voiceEnabled) {
          speak(reply, {
            onStart: () => setOrbState("speaking"),
            onEnd: () => setOrbState("idle"),
          });
        }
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
        if (voiceEnabled) {
          speak(reply, {
            onStart: () => setOrbState("speaking"),
            onEnd: () => setOrbState("idle"),
          });
        }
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
        {
          prompt: clean,
          context: messages
            .slice(-12)
            .map((message) => `${message.role === "user" ? "User" : "Veylo"}: ${message.text}`)
            .join("\n"),
        },
      );
      const reply = response.reply.trim() || "Veylo returned an empty response.";
      setMessages((current) => [
        ...current,
        { role: "assistant", text: reply, toolUsed: response.tool_used },
      ]);
      rememberTask(clean, reply, response.tool_used);
      if (voiceEnabled) {
        speak(reply, {
          onStart: () => setOrbState("speaking"),
          onEnd: () => setOrbState("idle"),
        });
      }
    } catch (error) {
      const detail = error instanceof Error ? error.message : String(error);
      setMessages((current) => [
        ...current,
        { role: "assistant", text: `Veylo couldn't complete that request: ${detail}` },
      ]);
      rememberTask(clean, `Veylo couldn't complete that request: ${detail}`, null);
      setOrbState("idle");
    } finally {
      isProcessingRef.current = false;
      setIsProcessing(false);
      wakeListeningRef.current = true;
      wakeCycleTimerRef.current = window.setTimeout(startWakeListening, 500);
    }
  };
  sendCommandRef.current = sendCommand;
  isProcessingRef.current = isProcessing;
  voiceEnabledRef.current = voiceEnabled;

  const startWakeListening = () => {
    if (!isSpeechRecognitionSupported() || isProcessingRef.current || !wakeListeningRef.current) return;
    wakeListeningRef.current = true;
    setIsListening(true);
    setOrbState("listening");

    wakeStopRef.current = startListening({
      continuous: true,
      onInterim: (transcript) => {
        setInterimTranscript(transcript);
      },
      onFinal: (transcript) => {
        const spoken = transcript.trim();
        const normalized = spoken.toLowerCase();
        const wakeMatch = /\b(?:hey\s+)?(?:veylo|velo)\b/i.exec(normalized);

        if (waitingForCommandRef.current) {
          waitingForCommandRef.current = false;
          setInterimTranscript("");
          if (spoken) void sendCommandRef.current(spoken);
          return;
        }

        if (wakeMatch) {
          const remainder = spoken
            .slice(wakeMatch.index + wakeMatch[0].length)
            .replace(/^[,\s]+/, "")
            .trim();
          setInterimTranscript("");
          if (remainder) {
            void sendCommandRef.current(remainder);
          } else {
            waitingForCommandRef.current = true;
            setInterimTranscript("Veylo — say your command");
            if (voiceEnabledRef.current) {
              speak("Yes?", {
                onStart: () => setOrbState("speaking"),
                onEnd: () => setOrbState("listening"),
              });
            }
          }
        }
      },
      onEnd: () => {
        setIsListening(false);
        if (wakeListeningRef.current && !isProcessingRef.current) {
          wakeCycleTimerRef.current = window.setTimeout(startWakeListening, 350);
        }
      },
      onError: (error) => {
        setIsListening(false);
        const permissionError =
          error.toLowerCase().includes("permission") ||
          error.toLowerCase().includes("denied") ||
          error.toLowerCase().includes("not allowed");
        if (permissionError) {
          wakeListeningRef.current = false;
          setMessages((current) => [
            ...current,
            { role: "assistant", text: `Hands-free microphone unavailable: ${error}` },
          ]);
          return;
        }
        if (error === "Speech recognition network error.") {
          wakeListeningRef.current = false;
          setMessages((current) => [
            ...current,
            { role: "assistant", text: "Hands-free voice is unavailable in this WebView: speech recognition network error. Typing and manual mic can still work if this WebView exposes a recognition service." },
          ]);
          return;
        }
        wakeListeningRef.current = true;
        wakeCycleTimerRef.current = window.setTimeout(startWakeListening, 3000);
      },
    });
  };

  useEffect(() => {
    const timer = window.setTimeout(() => {
      wakeListeningRef.current = true;
      startWakeListening();
    }, 500);
    return () => {
      window.clearTimeout(timer);
      if (wakeCycleTimerRef.current !== null) window.clearTimeout(wakeCycleTimerRef.current);
      wakeListeningRef.current = false;
      wakeStopRef.current?.();
    };
  }, []);

  const toggleMic = () => {
    if (isProcessing) return;
    if (wakeListeningRef.current) {
      wakeListeningRef.current = false;
      wakeStopRef.current?.();
      setIsListening(false);
    }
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
    listeningStopRef.current = startListening({
      onInterim: (transcript) => {
        setInterimTranscript(transcript);
        setCommand([voiceTranscriptRef.current, transcript].filter(Boolean).join(" ").trim());
      },
      onFinal: (transcript) => {
        voiceTranscriptRef.current = [voiceTranscriptRef.current, transcript].filter(Boolean).join(" ").trim();
        setInterimTranscript("");
        setCommand(voiceTranscriptRef.current);
      },
      onEnd: () => {
        isListeningRef.current = false;
        setIsListening(false);
        if (voiceTranscriptRef.current.trim()) {
          const transcript = voiceTranscriptRef.current;
          voiceTranscriptRef.current = "";
          setInterimTranscript("");
          void sendCommand(transcript);
        } else {
          setOrbState("idle");
        }
      },
      onError: (error) => {
        isListeningRef.current = false;
        setIsListening(false);
        setOrbState("idle");
        setMessages((current) => [
          ...current,
          { role: "assistant", text: `Microphone unavailable: ${error}` },
        ]);
      },
    });
  };

  const muteSpeaking = () => {
    stopSpeaking();
    setOrbState("idle");
  };

  const confirmAppInstall = async () => {
    if (!appProposal?.winget_id) return;
    setIsProcessing(true);
    setOrbState("thinking");
    try {
      const result = await invoke<{ success: boolean; exit_code: number | null; stderr: string }>(
        "install_app",
        { packageId: appProposal.winget_id },
      );
      const reply = result.success ? "Done." : `Installation failed: ${result.stderr || "Unknown error"}`;
      setMessages((current) => [
        ...current,
        { role: "assistant", text: reply, toolUsed: "install_app" },
      ]);
      rememberTask(appProposal.app, reply, "install_app");
      setAppProposal(null);
    } catch (error) {
      const detail = error instanceof Error ? error.message : String(error);
      setMessages((current) => [
        ...current,
        { role: "assistant", text: `Installation failed: ${detail}`, toolUsed: "install_app" },
      ]);
    } finally {
      setIsProcessing(false);
      setOrbState("idle");
    }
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
    const id = crypto.randomUUID();
    const chat: Chat = { id, title: "New chat", updatedAt: new Date().toISOString(), messages: [] };
    saveChats([chat, ...chats]);
    setActiveChatId(id);
    setMessages([]);
    setCommand("");
    setOrbState("idle");
  };

  const openChat = (chat: Chat) => {
    setActiveChatId(chat.id);
    setMessages(chat.messages);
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
              {chats.length === 0 ? (
                <p className="px-2 py-3 text-sm text-zinc-600">No chats yet</p>
              ) : (
                chats.map((chat) => (
                  <button
                    key={chat.id}
                    type="button"
                    onClick={() => openChat(chat)}
                    className="mb-1 w-full truncate rounded-lg px-3 py-2 text-left text-sm text-zinc-400 transition-colors hover:bg-white/5 hover:text-zinc-100"
                  >
                    {chat.title}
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
            {appProposal && (
              <div className="w-full max-w-xl rounded-2xl border border-amber-300/20 bg-amber-950/20 p-3 text-sm">
                <p className="font-medium text-zinc-200">{appProposal.app}</p>
                <p className="mt-1 text-xs text-zinc-400">{appProposal.summary}</p>
                {appProposal.official_source && (
                  <p className="mt-1 truncate text-xs text-zinc-500">{appProposal.official_source}</p>
                )}
                {appProposal.winget_id ? (
                  <div className="mt-3 flex justify-end gap-2">
                    <button
                      type="button"
                      onClick={() => setAppProposal(null)}
                      className="rounded-xl border border-white/10 px-3 py-2 text-xs text-zinc-300"
                    >
                      Cancel
                    </button>
                    <button
                      type="button"
                      onClick={confirmAppInstall}
                      disabled={isProcessing}
                      className="rounded-xl bg-zinc-100 px-3 py-2 text-xs text-zinc-950 disabled:opacity-50"
                    >
                      Confirm install
                    </button>
                  </div>
                ) : (
                  <button
                    type="button"
                    onClick={() => setAppProposal(null)}
                    className="mt-3 rounded-xl border border-white/10 px-3 py-2 text-xs text-zinc-300"
                  >
                    Close
                  </button>
                )}
              </div>
            )}
            <QuickActions onAction={handleQuickAction} />
            {interimTranscript && (
              <p className="max-w-xl truncate text-xs text-zinc-500" aria-live="polite">
                Hearing: {interimTranscript}
              </p>
            )}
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
            <button
              type="button"
              onClick={() => setVoiceEnabled((enabled) => !enabled)}
              className="rounded-full border border-white/10 px-3 py-1.5 text-xs text-zinc-400"
            >
              Voice {voiceEnabled ? "on" : "off"}
            </button>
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
