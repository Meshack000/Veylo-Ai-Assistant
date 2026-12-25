type SpeechRecognitionConstructor = new () => SpeechRecognitionLike;

type SpeechRecognitionLike = {
  continuous: boolean;
  interimResults: boolean;
  lang: string;
  start: () => void;
  stop: () => void;
  abort: () => void;
  onresult: ((event: SpeechRecognitionEventLike) => void) | null;
  onend: (() => void) | null;
  onerror: ((event: { error: string }) => void) | null;
};

type SpeechRecognitionEventLike = {
  resultIndex: number;
  results: ArrayLike<{
    isFinal: boolean;
    0: { transcript: string };
  }>;
};

declare global {
  interface Window {
    SpeechRecognition?: SpeechRecognitionConstructor;
    webkitSpeechRecognition?: SpeechRecognitionConstructor;
  }
}

type StartListeningOptions = {
  onInterim: (text: string) => void;
  onFinal: (text: string) => void;
  onError: (error: string) => void;
  onEnd: () => void;
  continuous?: boolean;
};

type SpeakOptions = {
  onStart?: () => void;
  onEnd?: () => void;
};

export function isSpeechRecognitionSupported(): boolean {
  return typeof window !== "undefined" && Boolean(window.SpeechRecognition ?? window.webkitSpeechRecognition);
}

export function startListening(options: StartListeningOptions): () => void {
  if (typeof window === "undefined") {
    options.onError("Speech recognition is unavailable.");
    options.onEnd();
    return () => undefined;
  }

  const Recognition = window.SpeechRecognition ?? window.webkitSpeechRecognition;
  if (!Recognition) {
    options.onError("Speech recognition is not supported in this WebView.");
    options.onEnd();
    return () => undefined;
  }

  const recognition = new Recognition();
  recognition.continuous = options.continuous ?? false;
  recognition.interimResults = true;
  recognition.lang = "en-US";

  recognition.onresult = (event) => {
    let interim = "";
    for (let index = event.resultIndex; index < event.results.length; index += 1) {
      const transcript = event.results[index][0].transcript.trim();
      if (event.results[index].isFinal) {
        if (transcript) options.onFinal(transcript);
      } else {
        interim = `${interim} ${transcript}`.trim();
      }
    }
    options.onInterim(interim);
  };
  recognition.onend = options.onEnd;
  recognition.onerror = (event) => {
    const messages: Record<string, string> = {
      "not-allowed": "Microphone permission was denied.",
      "service-not-allowed": "Speech recognition permission was denied.",
      "no-speech": "I didn't hear anything.",
      "audio-capture": "No microphone was found.",
      network: "Speech recognition network error.",
    };
    options.onError(messages[event.error] ?? `Speech recognition error: ${event.error}.`);
  };

  try {
    recognition.start();
  } catch (error) {
    options.onError(error instanceof Error ? error.message : String(error));
    options.onEnd();
  }

  return () => {
    try {
      recognition.stop();
    } catch {
      // Recognition may already have stopped.
    }
  };
}

export function speak(text: string, options: SpeakOptions = {}) {
  if (typeof window === "undefined" || !("speechSynthesis" in window) || typeof SpeechSynthesisUtterance === "undefined") {
    options.onEnd?.();
    return;
  }

  window.speechSynthesis.cancel();
  if (!text.trim()) {
    options.onEnd?.();
    return;
  }

  const utterance = new SpeechSynthesisUtterance(text);
  const voices = window.speechSynthesis.getVoices();
  const preferred =
    voices.find((voice) => /Microsoft David/i.test(voice.name)) ??
    voices.find((voice) => /Microsoft Zira/i.test(voice.name)) ??
    voices.find((voice) => /Microsoft Mark/i.test(voice.name)) ??
    voices.find((voice) => /^en(-|_)/i.test(voice.lang));
  if (preferred) utterance.voice = preferred;
  utterance.lang = "en-US";
  utterance.onstart = () => options.onStart?.();
  utterance.onend = () => options.onEnd?.();
  utterance.onerror = () => options.onEnd?.();
  window.speechSynthesis.speak(utterance);
}

export function stopSpeaking() {
  if (typeof window !== "undefined" && "speechSynthesis" in window) {
    window.speechSynthesis.cancel();
  }
}
