import React, { useState, useEffect, useRef } from "react";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { Pill, PillState } from "./components/Pill";

interface ForegroundApp {
  name: string;
  exe_path: string;
  icon_data_url: string | null;
  hwnd?: number;
}

interface UserSettings {
  pill_edge_animation: boolean;
  language: string;
  play_sound: boolean;
  sound_volume: number;
}

export default function PillWindow() {
  const [state, setState] = useState<PillState>("silent");
  const [micBands, setMicBands] = useState<number[]>([]);
  const [copiedOnly, setCopiedOnly] = useState(false);
  const [retryAt, setRetryAt] = useState<number | null>(null);
  const [now, setNow] = useState(Date.now);
  const hideTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [wordCount, setWordCount] = useState<number>(0);
  const [countdownRemaining, setCountdownRemaining] = useState<number | null>(null);
  const [errorMessage, setErrorMessage] = useState<string>("Error");
  const [errorDetail, setErrorDetail] = useState("");
  const [hasRaw, setHasRaw] = useState(false);
  const [nextPreset, setNextPreset] = useState("en");
  const [errorType, setErrorType] = useState<string>("");
  const [edgeAnimEnabled, setEdgeAnimEnabled] = useState<boolean>(true);
  const [activeApp, setActiveApp] = useState<ForegroundApp>({
    name: "Spitit",
    exe_path: "",
    icon_data_url: null,
  });

  const soundSettingsRef = useRef<{ play_sound: boolean; volume: number }>({
    play_sound: true,
    volume: 0.7,
  });

  useEffect(() => {
    if (retryAt === null || retryAt <= Date.now()) return;
    const timer = setInterval(() => {
      setNow(Date.now());
      if (Date.now() >= retryAt) clearInterval(timer);
    }, 250);
    return () => clearInterval(timer);
  }, [retryAt]);

  useEffect(() => {
    invoke("set_pill_layout", { expanded: state === "error", passThrough: state === "processing" }).catch(() => {});
  }, [state]);

  // Load initial settings
  useEffect(() => {
    invoke<UserSettings>("get_all_settings")
      .then((s) => {
        if (s) {
          setNextPreset(s.language);
          if (s.pill_edge_animation !== undefined) {
            setEdgeAnimEnabled(s.pill_edge_animation);
          }
          soundSettingsRef.current = {
            play_sound: s.play_sound ?? true,
            volume: (s.sound_volume ?? 70) / 100,
          };
        }
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    const preventContext = (e: MouseEvent) => e.preventDefault();
    window.addEventListener("contextmenu", preventContext);

    // 1. Live real-time mic level from Rust (30-50 Hz)
    const unlistenLevel = listen<number[]>("mic_bands", (event) => {
      setMicBands(event.payload);
    });

    // 2. Countdown in last 10 seconds (Section 4.3)
    const unlistenCountdown = listen<number>("countdown_remaining", (event) => {
      setCountdownRemaining(event.payload);
    });

    // 3. Audio Chimes: Start and Done (Section 2.3 - Exactly once per event)
    const unlistenStartSound = listen("play_start_sound", () => {
      if (soundSettingsRef.current.play_sound) {
        try {
          const audio = new Audio("/sound/start.wav");
          audio.volume = soundSettingsRef.current.volume;
          audio.play().catch(() => {});
        } catch {}
      }
    });

    const unlistenDoneSound = listen("play_done_sound", () => {
      if (soundSettingsRef.current.play_sound) {
        try {
          const audio = new Audio("/sound/done.wav");
          audio.volume = soundSettingsRef.current.volume;
          audio.play().catch(() => {});
        } catch {}
      }
    });

    // 4. Live settings changes from main window (Pill edge animation, sound, volume)
    const unlistenSettings = listen<UserSettings>("settings_updated", (event) => {
      const s = event.payload;
      if (s) {
        setNextPreset(s.language);
        if (s.pill_edge_animation !== undefined) {
          setEdgeAnimEnabled(s.pill_edge_animation);
        }
        soundSettingsRef.current = {
          play_sound: s.play_sound ?? true,
          volume: (s.sound_volume ?? 70) / 100,
        };
      }
    });

    const scheduleHide = (ms: number) => {
      clearTimeout(hideTimer.current);
      hideTimer.current = setTimeout(() => invoke("hide_pill_window").catch(() => {}), ms);
    };

    const unlistenState = listen<string>("recording_state", ({ payload: s }) => {
      clearTimeout(hideTimer.current);
      setRetryAt(null);
      setCountdownRemaining(null);
      if (s === "recording") {
        setMicBands([]);
        setState("recording");
      } else if (s === "processing") {
        setState("processing");
      } else if (s === "cancelled") {
        setState("cancelled");
        scheduleHide(900);
      } else if (s.startsWith("error:")) {
        const retryInfo = /^error:retry:(\d+):([A-Z_]+)(:raw)?$/.exec(s);
        const raw = retryInfo ? retryInfo[2] : s.slice(6).trim();
        const code = raw.split(":", 1)[0];
        const details = raw.includes(":") ? raw.slice(raw.indexOf(":") + 1).trim() : "";
        const messages: Record<string, [string, string, string?]> = {
          ERR_MIC_PRIVACY: ["Microphone blocked", "Allow desktop apps to use the microphone in Windows Settings.", "privacy"],
          ERR_PERMISSION_DENIED: ["Microphone unavailable", "Windows could not open this microphone. Check access and try again.", "privacy"],
          ERR_NO_DEVICE: ["No microphone found", "Connect a microphone or select an available input.", "sound_settings"],
          ERR_DEVICE_BUSY: ["Microphone in use", "Close the app holding this microphone or choose a different input.", "sound_settings"],
          ERR_NO_SPEECH: ["No speech heard", "Try again closer to the mic or turn on Quiet Voice in the tray."],
          ERR_NO_API_KEY: ["No Groq key", "Add a Groq API key in Settings, then retry this clip.", "api_key"],
          ERR_INVALID_KEY: ["Groq key rejected", "Check your API key in Settings, then retry.", "api_key"],
          ERR_RATE_LIMIT: ["Groq rate limited", "Groq paused transcription requests. Retry the saved recording after the countdown."],
          ERR_TEXT_RATE_LIMIT: ["Groq text limit reached", "The speech was transcribed, but Groq paused text processing. Retry without resending audio."],
          ERR_TIMEOUT: ["Request timed out", "Groq did not respond in time. Retry when your connection is stable."],
          ERR_NETWORK: ["Network error", "Spitit could not reach Groq. Check your network, then retry."],
          ERR_ROMANIZE: ["Hinglish conversion failed", "Retry to write the saved transcript in Roman letters without uploading audio again."],
          ERR_TRANSLATE: ["English translation failed", "Retry to translate the saved transcript without uploading audio again."],
          ERR_FORMAT: ["Formatting failed", "Copy the raw transcript now, or retry formatting without uploading audio again."],
          ERR_ELEVATED: ["Copied to clipboard", "The destination runs as administrator. Press Ctrl+V there to paste."],
          ERR_PASTE_COPIED: ["Copied to clipboard", "Spitit couldn't safely auto-paste. Press Ctrl+V where you want the text."],
        };
        const [title, message, action] = messages[code] ?? [retryInfo ? "Groq request failed" : "Dictation error", details || raw];
        setState("error");
        setErrorMessage(title);
        setErrorDetail(message);
        setErrorType(action ?? "");
        setHasRaw(Boolean(retryInfo?.[3]));
        if (retryInfo) {
          const received = Date.now();
          setNow(received);
          setRetryAt(received + Number(retryInfo[1]) * 1000);
        }
      }
    });

    const unlistenMeta = listen<{ word_count: number; copied_only: boolean }>("transcript_meta", ({ payload }) => {
      setWordCount(payload.word_count);
      setCopiedOnly(payload.copied_only);
      setState("done");
      setRetryAt(null);
      setCountdownRemaining(null);
      scheduleHide(1400);
    });

    // 6. Foreground app changed
    const unlistenApp = listen<ForegroundApp>("dictation_target", (event) => {
      if (event.payload) {
        setActiveApp(event.payload);
      }
    });

    return () => {
      clearTimeout(hideTimer.current);
      unlistenLevel.then((f) => f());
      unlistenCountdown.then((f) => f());
      unlistenStartSound.then((f) => f());
      unlistenDoneSound.then((f) => f());
      unlistenSettings.then((f) => f());
      unlistenState.then((f) => f());
      unlistenMeta.then((f) => f());
      unlistenApp.then((f) => f());
      window.removeEventListener("contextmenu", preventContext);
    };
  }, []);

  // Save pill position after drag
  const handleMouseUp = async () => {
    try {
      const appWindow = getCurrentWebviewWindow();
      const pos = await appWindow.outerPosition();
      await invoke("save_pill_position", { x: pos.x, y: pos.y });
    } catch {}
  };

  // Section 2.2: Controlled mouse drag — native and Tauri window drag
  const handleMouseDown = async (e: React.MouseEvent) => {
    if (e.button === 0) {
      try {
        await invoke("start_pill_drag");
        await handleMouseUp();
      } catch {
        try {
          const appWindow = getCurrentWebviewWindow();
          await appWindow.startDragging();
          await handleMouseUp();
        } catch (err) {
          console.error("Window drag error:", err);
        }
      }
    }
  };

  // Section 4.5: Honest error click actions — open exact settings page
  const handleActionForError = () => {
    if (errorType === "privacy") {
      invoke("open_windows_settings", { uri: "ms-settings:privacy-microphone" }).catch(() => {});
    } else if (errorType === "sound_settings") {
      invoke("open_windows_settings", { uri: "ms-settings:sound" }).catch(() => {});
    } else {
      invoke("open_api_key_settings").catch(() => {});
    }
  };

  return (
    <div
      style={{
        width: "100%",
        height: "100%",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        background: "transparent",
        overflow: "hidden",
        userSelect: "none",
        pointerEvents: "none",
      }}
      onContextMenu={(e) => e.preventDefault()}
    >
      <Pill
        state={state}
        micBands={micBands}
        copiedOnly={copiedOnly}
        wordCount={wordCount}
        errorMessage={errorMessage}
        errorDetail={errorDetail}
        nextPreset={nextPreset}
        onPreset={(language) => invoke("set_app_language", { language }).catch(() => {})}
        onCancel={() => invoke("cancel_recording").catch(() => {})}
        onCopyRaw={hasRaw ? () => {
          invoke("copy_failed_raw").then(() => setErrorDetail("Raw text copied. You can still retry formatting.")).catch(() => {});
        } : undefined}
        countdownRemaining={countdownRemaining}
        appName={activeApp.name}
        appIconUrl={activeApp.icon_data_url}
        enableEdgeAnimation={edgeAnimEnabled}
        onMouseDownDrag={handleMouseDown}
        onClickError={errorType ? handleActionForError : undefined}
        retrySeconds={retryAt === null ? null : Math.max(0, Math.ceil((retryAt - now) / 1000))}
        onRetry={() => invoke("retry_dictation").catch(() => {})}
        onDismiss={() => {
          setRetryAt(null);
          (retryAt === null ? Promise.resolve() : invoke("discard_failed_dictation"))
            .then(() => invoke("hide_pill_window")).then(() => setState("silent")).catch(() => {});
        }}
      />
    </div>
  );
}
