"use client";

import { FolderSearch, Globe, Volume2 } from "lucide-react";

type QuickActionsProps = {
  onAction: (prompt: string) => void;
};

const actions = [
  { label: "Open Chrome", prompt: "Open Chrome", icon: Globe },
  { label: "Volume", prompt: "Adjust system volume", icon: Volume2 },
  { label: "Find File", prompt: "Search my files", icon: FolderSearch },
];

export function QuickActions({ onAction }: QuickActionsProps) {
  return (
    <div className="flex w-full flex-wrap justify-center gap-2">
      {actions.map(({ label, prompt, icon: Icon }) => (
        <button
          key={label}
          type="button"
          onClick={() => onAction(prompt)}
          className="flex shrink-0 items-center gap-2 rounded-full border border-white/10 bg-zinc-900/80 px-3 py-2 text-xs text-zinc-300 backdrop-blur-md transition hover:border-white/20 hover:bg-zinc-800 hover:text-zinc-100"
        >
          <Icon size={14} strokeWidth={1.7} />
          {label}
        </button>
      ))}
    </div>
  );
}
