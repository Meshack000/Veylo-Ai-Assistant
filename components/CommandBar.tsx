"use client";

import { ArrowUp, Mic, MicOff } from "lucide-react";

type CommandBarProps = {
  value: string;
  onChange: (value: string) => void;
  onSubmit: () => void;
  isListening: boolean;
  onToggleMic: () => void;
  disabled?: boolean;
};

export function CommandBar({
  value,
  onChange,
  onSubmit,
  isListening,
  onToggleMic,
  disabled = false,
}: CommandBarProps) {
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (!disabled && value.trim()) onSubmit();
      }}
      className="mx-auto flex w-full max-w-xl items-center gap-2 rounded-2xl border border-white/15 bg-zinc-900/90 p-2 text-zinc-100 shadow-2xl shadow-black/30 backdrop-blur-md"
    >
      <button
        type="button"
        onClick={onToggleMic}
        disabled={disabled}
        aria-label={isListening ? "Turn microphone off" : "Turn microphone on"}
        aria-pressed={isListening}
        className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl text-zinc-400 transition hover:bg-white/5 hover:text-zinc-100 disabled:opacity-50"
      >
        {isListening ? <MicOff size={19} /> : <Mic size={19} />}
      </button>
      <input
        value={value}
        onChange={(event) => onChange(event.target.value)}
        disabled={disabled}
        placeholder="Ask Veylo or give a laptop command..."
        className="min-w-0 flex-1 border-0 bg-transparent px-1 text-sm text-zinc-100 outline-none placeholder:text-zinc-500 disabled:opacity-60"
      />
      <button
        type="submit"
        disabled={disabled || !value.trim()}
        aria-label="Send command"
        className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-zinc-100 text-zinc-950 transition hover:bg-white disabled:cursor-not-allowed disabled:opacity-30"
      >
        <ArrowUp size={19} />
      </button>
    </form>
  );
}
