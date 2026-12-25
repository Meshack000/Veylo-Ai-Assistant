"use client";

import { motion } from "framer-motion";

export type OrbState = "idle" | "listening" | "thinking" | "speaking";

const scaleByState: Record<OrbState, number> = {
  idle: 1,
  listening: 1.08,
  thinking: 1.03,
  speaking: 1.06,
};

export function VoiceOrb({ state }: { state: OrbState }) {
  const baseScale = scaleByState[state];

  return (
    <div
      className="relative flex h-36 w-36 shrink-0 items-center justify-center"
      aria-label={`Veylo orb: ${state}`}
    >
      {[0, 1].map((ring) => (
        <motion.div
          key={ring}
          className="absolute inset-0 rounded-full border border-white/10"
          animate={{
            scale:
              state === "idle"
                ? [baseScale, baseScale + 0.04, baseScale]
                : state === "speaking"
                  ? [baseScale, baseScale + 0.12, baseScale - 0.03, baseScale]
                  : [baseScale, baseScale + (state === "listening" ? 0.14 : 0.08), baseScale],
            opacity:
              state === "thinking" || state === "speaking"
                ? [0.28, 0.55, 0.28]
                : [0.18, 0.32, 0.18],
          }}
          transition={{
            duration: state === "listening" ? 0.8 : state === "thinking" ? 1.8 : state === "speaking" ? 0.65 : 4,
            repeat: Infinity,
            ease: "easeInOut",
            delay: ring * 0.35,
          }}
        />
      ))}
      <motion.div
        className="relative h-24 w-24 shrink-0 rounded-full border border-white/20 bg-[radial-gradient(circle_at_35%_30%,rgba(255,255,255,0.16),rgba(24,24,27,0.92)_58%,rgba(9,9,11,1)_100%)] shadow-[0_0_30px_rgba(255,255,255,0.05)] backdrop-blur-md"
        animate={
          state === "thinking"
            ? { scale: [baseScale, baseScale + 0.06, baseScale], rotate: [0, 8, -8, 0] }
            : { scale: baseScale }
        }
        transition={
          state === "thinking"
            ? { duration: 1.4, repeat: Infinity, ease: "easeInOut" }
            : { type: "spring", stiffness: 90, damping: 18 }
        }
      >
        <motion.div
          className="absolute inset-[22%] rounded-full bg-white/10"
          animate={{
            scale:
              state === "thinking" || state === "speaking"
                ? [0.72, 1, 0.72]
                : [0.85, 1, 0.85],
          }}
          transition={{
            duration: state === "thinking" ? 1.1 : state === "speaking" ? 0.65 : 3.2,
            repeat: Infinity,
            ease: "easeInOut",
          }}
        />
      </motion.div>
    </div>
  );
}
