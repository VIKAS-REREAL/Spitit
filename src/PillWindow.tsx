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

  // Load initial settings
  useEffect(() => {
    invoke<UserSettings>("get_all_settings")
      .then((s) => {
        if (s) {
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
        const retryInfo = /^error:retry:(\d+):(.+)$/.exec(s);
        const raw = retryInfo ? retryInfo[2] : s.slice(6).trim();
        setState("error");
        setErrorType("");
        if (raw.startsWith("ERR_MIC_PRIVACY") || raw.startsWith("ERR_PERMISSION_DENIED")) {
          setErrorMessage("Mic blocked (Fix)");
          setErrorType("privacy");
        } else if (raw.startsWith("ERR_NO_DEVICE") || raw.startsWith("ERR_DEVICE_BUSY")) {
          setErrorMessage(raw.startsWith("ERR_NO_DEVICE") ? "No mic found" : "Mic in use");
          setErrorType("sound_settings");
        } else if (raw.startsWith("ERR_NO_SPEECH")) {
          setErrorMessage("No speech heard");
        } else if (raw.startsWith("ERR_NO_API_KEY") || raw.startsWith("ERR_INVALID_KEY")) {
          setErrorMessage(raw.startsWith("ERR_NO_API_KEY") ? "No Groq key" : "Invalid key");
          setErrorType("api_key");
        } else if (raw === "ERR_RATE_LIMIT" || raw === "ERR_ROMAN_RATE_LIMIT") {
          setErrorMessage("Rate limited");
        } else if (raw === "ERR_TIMEOUT") {
          setErrorMessage("Timed out");
        } else if (raw === "ERR_NETWORK") {
          setErrorMessage("Network error");
        } else if (raw === "ERR_ROMANIZE") {
          setErrorMessage("Hinglish failed");
        } else if (raw.startsWith("ERR_ELEVATED") || raw.startsWith("ERR_PASTE_COPIED")) {
          setErrorMessage("Copied · Ctrl+V");
        } else {
          setErrorMessage(retryInfo ? "Groq error" : "Dictation error");
        }
        if (retryInfo) {
          const received = Date.now();
          setNow(received);
          setRetryAt(received + Number(retryInfo[1]) * 1000);
        } else {
          scheduleHide(3400);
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

    // 7. Esc key cancel
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        invoke("cancel_recording").catch(() => {});
      }
    };
    window.addEventListener("keydown", handleKeyDown);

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
      window.removeEventListener("keydown", handleKeyDown);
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

  useEffect(() => {
    window.addEventListener("mouseup", handleMouseUp);
    return () => window.removeEventListener("mouseup", handleMouseUp);
  }, []);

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
        countdownRemaining={countdownRemaining}
        appName={activeApp.name}
        appIconUrl={activeApp.icon_data_url}
        enableEdgeAnimation={edgeAnimEnabled}
        onMouseDownDrag={handleMouseDown}
        onClickError={errorType ? handleActionForError : undefined}
        retrySeconds={retryAt === null ? null : Math.max(0, Math.ceil((retryAt - now) / 1000))}
        onRetry={() => invoke("retry_dictation").catch(() => {})}
        onDismiss={() => {
          invoke("discard_failed_dictation").then(() => invoke("hide_pill_window")).catch(() => {});
        }}
      />
    </div>
  );
}
