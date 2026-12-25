import { GROQ_KEYS_URL, PRIVACY_URL } from "./projectLinks";
import { version as appVersion } from "../package.json";
import { DICTATION_PRESETS, presetName } from "./dictationPresets";
import React, { useState, useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import "./App.css";

type NavTab = "dashboard" | "dictation" | "api_key" | "language" | "sound" | "history" | "system";

interface HistoryRecord {
  id: number;
  text: string;
  word_count: number;
  duration_secs: number;
  wpm: number;
  app_name: string;
  app_icon: string | null;
  language: string;
  timestamp_ms: number;
  formatted_date: string;
}

interface DailyActivity {
  day: string;
  date: string;
  words: number;
  is_today: boolean;
}

interface DashboardStats {
  total_words: number;
  words_today: number;
  words_this_week: number;
  avg_wpm: number;
  time_saved_mins: number;
  avg_words_per_dictation: number;
  daily_activity: DailyActivity[];
  top_apps: [string, number][];
  today_audio_seconds: number;
  total_dictations: number;
  is_empty: boolean;
}

interface AudioDeviceInfo {
  name: string;
  is_default: boolean;
}



interface UserSettings {
  hotkey_preset: number;
  hotkey_combo: string;
  hold_hotkey: string;
  toggle_hotkey: string;
  mode: string;
  language: string;
  auto_paste: boolean;
  copy_to_clipboard: boolean;
  play_sound: boolean;
  sound_volume: number;
  start_with_windows: boolean;
  pill_edge_animation: boolean;
  minimum_hold_time_ms: number;
  silence_threshold: number;
  microphone_device: string;
  quiet_voice: boolean;
  save_history: boolean;
  keep_stats: boolean;
  onboarding_completed: boolean;
}

export interface HotkeyPreset {
  id: number;
  name: string;
  description: string;
  keysLabel: string;
}

export const HOTKEY_PRESETS: HotkeyPreset[] = [
  {
    id: 0,
    name: "Alt + Space",
    description: "High Hold conflict: Windows may open the window menu; Tab can switch apps.",
    keysLabel: "Left Alt + Space",
  },
  {
    id: 1,
    name: "Alt + Left Shift",
    description: "High Hold conflict: adding Tab can switch apps backward; layout shortcuts may also fire.",
    keysLabel: "Left Alt + Left Shift",
  },
  {
    id: 2,
    name: "Ctrl + Shift",
    description: "High Hold conflict: modifies scrolling, selection, tabs and some keyboard layouts.",
    keysLabel: "Left Ctrl + Left Shift",
  },
  {
    id: 3,
    name: "Right Alt",
    description: "Layout dependent: Right Alt may be AltGr for typing symbols. Avoid it on those layouts.",
    keysLabel: "Right Alt only",
  },
  {
    id: 4,
    name: "Ctrl + Alt + Space",
    description: "High Hold conflict: leaves two modifiers held; can overlap app or accessibility shortcuts.",
    keysLabel: "Ctrl + Alt + Space",
  },
  {
    id: 5,
    name: "Left Ctrl + Space",
    description: "Medium Hold conflict: Ctrl can change scrolling or tabs; some editors and IMEs use Ctrl+Space.",
    keysLabel: "Left Ctrl + Space",
  },
];

const DEFAULT_SETTINGS: UserSettings = {
  hotkey_preset: 1,
  hotkey_combo: "alt_shift",
  hold_hotkey: "Alt+LShift",
  toggle_hotkey: "Ctrl+Space",
  mode: "hold",
  language: "en",
  auto_paste: true,
  copy_to_clipboard: true,
  play_sound: true,
  sound_volume: 70,
  start_with_windows: false,
  pill_edge_animation: true,
  minimum_hold_time_ms: 250,
  silence_threshold: 0.0015,
  microphone_device: "Built-in mic (preferred)",
  quiet_voice: false,
  save_history: false,
  keep_stats: false,
  onboarding_completed: true,
};

export default function App() {
  const [showSplash, setShowSplash] = useState(true);
  const [activeTab, setActiveTab] = useState<NavTab>("dashboard");
  const [settings, setSettings] = useState<UserSettings>(DEFAULT_SETTINGS);

  // API Key state
  const [apiKey, setApiKey] = useState("");
  const [hasKey, setHasKey] = useState(false);
  const [canAutostart, setCanAutostart] = useState(false);
  const [startupError, setStartupError] = useState(false);
  const [persistentHistory, setPersistentHistory] = useState(true);
  const [showKey, setShowKey] = useState(false);
  const [revealedKey, setRevealedKey] = useState("");
  const [revealingKey, setRevealingKey] = useState(false);
  const revealRequest = useRef(0);
  const revealTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const fnTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [fnCheck, setFnCheck] = useState("");
  const clearKeyReveal = () => {
    ++revealRequest.current;
    clearTimeout(revealTimer.current);
    setRevealedKey("");
    setShowKey(false);
    setRevealingKey(false);
  };
  useEffect(() => {
    clearKeyReveal();
    const onVisibility = () => { if (document.hidden) clearKeyReveal(); };
    window.addEventListener("blur", clearKeyReveal);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.removeEventListener("blur", clearKeyReveal);
      document.removeEventListener("visibilitychange", onVisibility);
      clearTimeout(revealTimer.current);
      clearTimeout(fnTimer.current);
      ++revealRequest.current;
    };
  }, [activeTab]);
  const [keyStatus, setKeyStatus] = useState<string>("");
  const [keyStatusType, setKeyStatusType] = useState<"idle" | "testing" | "success" | "error">("idle");

  // Dashboard Stats & History state
  const [stats, setStats] = useState<DashboardStats | null>(null);
  const [history, setHistory] = useState<HistoryRecord[]>([]);
  const [historySearch, setHistorySearch] = useState("");
  const [copiedId, setCopiedId] = useState<number | null>(null);

  // Hardware & Windows state
  const [micList, setMicList] = useState<AudioDeviceInfo[]>([]);
  const [liveMicLevel, setLiveMicLevel] = useState<number>(0);
  const [quietSaving, setQuietSaving] = useState(false);
  const [quietSaveError, setQuietSaveError] = useState(false);
  const [isClipHistoryOn, setIsClipHistoryOn] = useState<boolean>(true);
  const [testDictationText, setTestDictationText] = useState("");

  const settingsRef = useRef(settings);
  useEffect(() => {
    settingsRef.current = settings;
  }, [settings]);

  // Initial load
  useEffect(() => {
    const splashTimer = setTimeout(() => setShowSplash(false), 800);

    // 1. Load API key
    invoke<boolean>("has_api_key")
      .then((k) => {
        if (k) {
          setHasKey(true);
          setKeyStatusType("success");
          setKeyStatus("A Groq key is saved. Test Connection to verify it.");
        } else {
          setKeyStatusType("idle");
          setKeyStatus("Enter your Groq key to activate voice dictation");
          setActiveTab("api_key");
        }
      })
      .catch(() => {});

    invoke<boolean>("has_persistent_history").then(setPersistentHistory).catch(() => {});
    invoke<boolean>("can_configure_autostart").then(setCanAutostart).catch(() => {});

    // 2. Load Settings
    invoke<UserSettings>("get_all_settings")
      .then((s) => {
        if (s) {
          setSettings(s);
        }
      })
      .catch(() => {});

    // 3. Load Dashboard Stats
    loadStats();

    // 4. Load SQLite History & Migrate old localStorage items
    migrateOldLocalStorageHistory();
    loadHistory();

    // 5. Query Windows Clipboard History status & Microphone list
    invoke<boolean>("is_clipboard_history_enabled")
      .then((enabled) => setIsClipHistoryOn(enabled))
      .catch(() => {});

    invoke<AudioDeviceInfo[]>("list_mics")
      .then((mics) => setMicList(mics))
      .catch(() => {});

    // 6. Event listeners
    const unlistenLevel = listen<number>("mic_level", (event) => {
      setLiveMicLevel(event.payload || 0);
    });

    const unlistenMeta = listen<HistoryRecord>("transcript_meta", (event) => {
      if (event.payload?.text) {
        setTestDictationText(event.payload.text);
        // Refresh dashboard & history
        loadStats();
        loadHistory();
      }
    });

    const unlistenSettings = listen<UserSettings>("settings_updated", ({ payload }) => {
      setSettings(payload);
    });

    const unlistenKey = listen<boolean>("api_key_changed", ({ payload }) => {
      setHasKey(payload);
      setKeyStatusType(payload ? "success" : "idle");
      setKeyStatus(payload ? "A Groq key is saved. Test Connection to verify it." : "No Groq key is saved.");
    });
    const unlistenTab = listen<NavTab>("navigate_tab", (event) => {
      if (event.payload) {
        setActiveTab(event.payload);
      }
    });

    return () => {
      clearTimeout(splashTimer);
      unlistenLevel.then((f) => f());
      unlistenMeta.then((f) => f());
      unlistenSettings.then((f) => f());
      unlistenTab.then((f) => f());
      unlistenKey.then((f) => f());
    };
  }, []);

  const loadStats = () => {
    invoke<DashboardStats>("get_dashboard_stats")
      .then((res) => setStats(res))
      .catch(() => {});
  };

  const loadHistory = (query?: string) => {
    invoke<HistoryRecord[]>("get_history", { search: query ?? historySearch, limit: 100 })
      .then((records) => setHistory(records))
      .catch(() => {});
  };

  // Clean migration of old localStorage history (Section 4.8)
  const migrateOldLocalStorageHistory = () => {
    try {
      const raw = localStorage.getItem("spitit_history");
      if (raw) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed) && parsed.length > 0) {
          // Discard or clean old fake demo items
          localStorage.removeItem("spitit_history");
        }
      }
    } catch {}
  };

  const updateSetting = <K extends keyof UserSettings>(key: K, value: UserSettings[K]) => {
    const next = { ...settings, [key]: value };
    setSettings(next);
    invoke("save_all_settings", { newSettings: next }).catch(() => {});
  };

  const changeQuietVoice = async (quietVoice: boolean) => {
    setQuietSaving(true);
    setQuietSaveError(false);
    try {
      const saved = await invoke<{ quiet_voice: boolean }>("set_quiet_voice", { quietVoice });
      setSettings((current) => ({ ...current, quiet_voice: saved.quiet_voice }));
    } catch {
      setQuietSaveError(true);
    } finally {
      setQuietSaving(false);
    }
  };

  const toggleKeyVisibility = async () => {
    if (showKey) { clearKeyReveal(); return; }
    if (apiKey || !hasKey) { setShowKey(true); return; }
    const request = ++revealRequest.current;
    setRevealingKey(true);
    try {
      const key = await invoke<string>("reveal_saved_api_key");
      if (request !== revealRequest.current) return;
      if (!key) throw new Error("No saved key");
      setRevealedKey(key);
      setShowKey(true);
      revealTimer.current = setTimeout(clearKeyReveal, 15000);
    } catch {
      if (request !== revealRequest.current) return;
      setKeyStatusType("error");
      setKeyStatus("Couldn’t reveal the saved key. Keep Settings focused and try again.");
    } finally {
      if (request === revealRequest.current) setRevealingKey(false);
    }
  };

  const handleTestKey = async () => {
    if (!apiKey.trim() && !hasKey) {
      setKeyStatusType("error");
      setKeyStatus("Please enter an API key first.");
      return;
    }
    setKeyStatusType("testing");
    setKeyStatus("Testing connection to Groq API...");
    try {
      const res = await invoke<string>("test_api_key", { apiKey: apiKey.trim() });
      setKeyStatusType("success");
      setKeyStatus(res || "Connection verified!");
    } catch (err: any) {
      setKeyStatusType("error");
      setKeyStatus(err || "Connection failed.");
    }
  };

  const handleSaveKey = async () => {
    try {
      await invoke("save_api_key", { apiKey: apiKey.trim() });
      setKeyStatusType("success");
      setHasKey(true);
      setApiKey("");
      clearKeyReveal();
      setKeyStatus("API key saved with Windows encryption.");
    } catch (err: any) {
      setKeyStatusType("error");
      setKeyStatus(`Failed to save: ${err}`);
    }
  };

  const handleRemoveKey = async () => {
    try {
      await invoke("save_api_key", { apiKey: "" });
      setHasKey(false);
      setApiKey("");
      clearKeyReveal();
      setKeyStatusType("idle");
      setKeyStatus("Saved Groq key removed.");
    } catch {
      setKeyStatusType("error");
      setKeyStatus("Could not remove the saved key.");
    }
  };

  const handleResetHotkeys = () => {
    updateSetting("hotkey_preset", 1);
  };

  const handleCopyHistory = (item: HistoryRecord) => {
    navigator.clipboard.writeText(item.text);
    setCopiedId(item.id);
    setTimeout(() => setCopiedId(null), 1800);
  };

  const handleDeleteHistoryItem = async (id: number) => {
    await invoke("delete_history_item", { id });
    loadHistory();
  };

  const handleClearHistory = async () => {
    await invoke("clear_history");
    loadHistory();
  };

  const handleResetStats = async () => {
    await invoke("reset_stats");
    loadStats();
  };

  const handleClose = async (e?: React.MouseEvent) => {
    e?.stopPropagation();
    try {
      await invoke("close_window");
    } catch {
      const win = getCurrentWebviewWindow();
      await win.hide();
    }
  };

  const handleMinimize = async (e?: React.MouseEvent) => {
    e?.stopPropagation();
    try {
      await invoke("minimize_window");
    } catch {
      const win = getCurrentWebviewWindow();
      await win.minimize();
    }
  };

  const handleMaximize = async (e?: React.MouseEvent) => {
    e?.stopPropagation();
    try {
      await invoke("toggle_maximize_window");
    } catch {
      const win = getCurrentWebviewWindow();
      await win.toggleMaximize();
    }
  };

  const openWindowsSettings = (uri: string) => {
    invoke("open_windows_settings", { uri }).catch(() => {});
  };

  const currentPreset =
    HOTKEY_PRESETS.find((p) => p.id === (settings.hotkey_preset ?? 1)) ||
    HOTKEY_PRESETS[1];
  const activeHotkeyDisplay = currentPreset.name;

  return (
    <div className="win-app" onContextMenu={(e) => e.preventDefault()}>
      {/* Splash Screen */}
      {showSplash && (
        <div className="win-splash-screen">
          <div className="win-splash-content">
            <img src="/icon.svg" alt="Spitit" className="win-splash-icon" />
            <h1 className="win-splash-title">Spitit</h1>
            <p className="win-splash-sub">High-Speed Voice Dictation</p>
            <div className="win-splash-loader">
              <div className="win-splash-loader-bar" />
            </div>
          </div>
        </div>
      )}


      {/* Windows 11 Titlebar */}
      <header className="win-titlebar">
        <div className="win-titlebar-left">
          <img src="/icon.svg" alt="Spitit" className="win-titlebar-icon" />
          <span className="win-titlebar-name">Spitit</span>
          <span className="win-titlebar-badge">v{appVersion}</span>
        </div>

        <div className="win-titlebar-spacer" />

        <div className="win-titlebar-right">
          <span className="win-shortcut-badge" title="Active Global Hotkey">
            {activeHotkeyDisplay}
          </span>

          <div className="win-controls" onMouseDown={(e) => e.stopPropagation()}>
            <button
              type="button"
              className="win-btn minimize"
              onClick={handleMinimize}
              title="Minimize"
              aria-label="Minimize"
            >
              <svg width="10" height="1" viewBox="0 0 10 1">
                <rect width="10" height="1" fill="currentColor" />
              </svg>
            </button>
            <button
              type="button"
              className="win-btn maximize"
              onClick={handleMaximize}
              title="Maximize / Restore"
              aria-label="Maximize"
            >
              <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
                <rect x="0.5" y="0.5" width="9" height="9" stroke="currentColor" strokeWidth="1" />
              </svg>
            </button>
            <button
              type="button"
              className="win-btn close"
              onClick={handleClose}
              title="Close to System Tray"
              aria-label="Close"
            >
              <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
                <path d="M1 1L9 9M9 1L1 9" stroke="currentColor" strokeWidth="1.2" />
              </svg>
            </button>
          </div>
        </div>
      </header>

      {/* Main Body: Sidebar + Panes */}
      <div className="win-body">
        {/* Sidebar */}
        <aside className="win-sidebar">
          <div className="win-sidebar-brand">
            <div className="win-brand-icon-wrap">
              <img src="/icon.svg" alt="Spitit" className="win-brand-icon" />
            </div>
            <div className="win-brand-meta">
              <span className="win-brand-title">Spitit</span>
              <span className="win-brand-desc">Local Dictation</span>
            </div>
          </div>

          <nav className="win-sidebar-nav">
            <button
              className={`win-nav-item ${activeTab === "dashboard" ? "active" : ""}`}
              onClick={() => setActiveTab("dashboard")}
            >
              <span className="win-nav-icon">
                <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <rect x="3" y="3" width="7" height="9" />
                  <rect x="14" y="3" width="7" height="5" />
                  <rect x="14" y="12" width="7" height="9" />
                  <rect x="3" y="16" width="7" height="5" />
                </svg>
              </span>
              <span className="win-nav-label">Dashboard</span>
            </button>

            <button
              className={`win-nav-item ${activeTab === "dictation" ? "active" : ""}`}
              onClick={() => setActiveTab("dictation")}
            >
              <span className="win-nav-icon">
                <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z" />
                  <path d="M19 10v2a7 7 0 0 1-14 0v-2" />
                  <line x1="12" y1="19" x2="12" y2="22" />
                </svg>
              </span>
              <span className="win-nav-label">Dictation</span>
            </button>

            <button
              className={`win-nav-item ${activeTab === "api_key" ? "active" : ""}`}
              onClick={() => setActiveTab("api_key")}
            >
              <span className="win-nav-icon">
                <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <circle cx="7.5" cy="15.5" r="5.5" />
                  <path d="m21 2-9.6 9.6" />
                  <path d="m15.5 7.5 3 3L22 7l-3-3" />
                </svg>
              </span>
              <span className="win-nav-label">API Key</span>
              {!hasKey && <span className="win-nav-badge-warn">!</span>}
            </button>

            <button
              className={`win-nav-item ${activeTab === "language" ? "active" : ""}`}
              onClick={() => setActiveTab("language")}
            >
              <span className="win-nav-icon">
                <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <circle cx="12" cy="12" r="10" />
                  <line x1="2" y1="12" x2="22" y2="12" />
                  <path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z" />
                </svg>
              </span>
              <span className="win-nav-label">Language</span>
            </button>

            <button
              className={`win-nav-item ${activeTab === "sound" ? "active" : ""}`}
              onClick={() => setActiveTab("sound")}
            >
              <span className="win-nav-icon">
                <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" />
                  <path d="M15.54 8.46a5 5 0 0 1 0 7.07" />
                  <path d="M19.07 4.93a10 10 0 0 1 0 14.14" />
                </svg>
              </span>
              <span className="win-nav-label">Sound & Pill</span>
            </button>

            <button
              className={`win-nav-item ${activeTab === "history" ? "active" : ""}`}
              onClick={() => {
                setActiveTab("history");
                loadHistory();
              }}
            >
              <span className="win-nav-icon">
                <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <circle cx="12" cy="12" r="10" />
                  <polyline points="12 6 12 12 16 14" />
                </svg>
              </span>
              <span className="win-nav-label">History</span>
              {history.length > 0 && (
                <span className="win-nav-badge-count">{history.length}</span>
              )}
            </button>

            <button
              className={`win-nav-item ${activeTab === "system" ? "active" : ""}`}
              onClick={() => setActiveTab("system")}
            >
              <span className="win-nav-icon">
                <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                  <circle cx="12" cy="12" r="3" />
                  <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z" />
                </svg>
              </span>
              <span className="win-nav-label">System</span>
            </button>
          </nav>

          <div className="win-sidebar-footer">
            <span className="win-hotkey-label">Active Trigger</span>
            <span className="win-hotkey-val">{activeHotkeyDisplay}</span>
          </div>
        </aside>

        {/* Content Pane */}
        <main className="win-main custom-scrollbar">
          {/* TAB 0: DASHBOARD */}
          {activeTab === "dashboard" && (
            <div className="win-pane">
              <div className="win-pane-header">
                <h2>Overview & Insights</h2>
                <p>Real-time speech analytics powered by local SQLite usage data.</p>
              </div>

              {/* Hero Status Card */}
              <div className={`win-hero-card ${!hasKey ? "warning-card" : ""}`}>
                <div className="win-hero-left">
                  <div className={`win-hero-dot ${!hasKey ? "warning" : ""}`} />
                  <div>
                    <div className="win-hero-title">
                      {hasKey ? "Groq Key Saved" : "Setup Required: Groq API Key Needed"}
                    </div>
                    <div className="win-hero-sub">
                      {hasKey ? (
                        <>
                          {settings.mode === "hold" ? "Hold" : "Press"} <strong>{activeHotkeyDisplay}</strong> to speak anywhere.
                        </>
                      ) : (
                        <>Enter your free Groq API key to activate voice dictation and speech recognition.</>
                      )}
                    </div>
                  </div>
                </div>
                <div className="win-hero-badges">
                  {!hasKey ? (
                    <button
                      className="win-btn-primary small"
                      onClick={() => setActiveTab("api_key")}
                      style={{ padding: "6px 14px", fontSize: "12px", whiteSpace: "nowrap" }}
                    >
                      Enter API Key ➔
                    </button>
                  ) : (
                    <>
                      <span className="win-hero-badge gold">
                        {presetName(settings.language)}
                      </span>
                      <span className="win-hero-badge">
                        {settings.mode === "hold" ? "Hold Mode" : "Toggle Mode"}
                      </span>
                    </>
                  )}
                </div>
              </div>

              {/* Honest Empty State if zero dictations (Section 2.4 & 4.8) */}
              {stats?.is_empty ? (
                <div className="win-dashboard-empty">
                  <h3>No Dictations Recorded Yet</h3>
                  <p>
                    Press <strong>{activeHotkeyDisplay}</strong> to speak anywhere in Windows. Your
                    words, speaking speed (WPM), and app statistics will appear here in real-time.
                  </p>
                </div>
              ) : (
                <>
                  {/* 4 Core Real Stat Cards */}
                  <div className="win-stats-grid">
                    <div className="win-stat-card">
                      <div className="win-stat-header">
                        <span>Total Words</span>
                        <span className="win-stat-icon">📝</span>
                      </div>
                      <div className="win-stat-val accent">{stats?.total_words || 0}</div>
                      <div className="win-stat-sub">Dictated through Spitit</div>
                    </div>

                    <div className="win-stat-card">
                      <div className="win-stat-header">
                        <span>Words Today</span>
                        <span className="win-stat-icon">⚡</span>
                      </div>
                      <div className="win-stat-val">{stats?.words_today || 0}</div>
                      <div className="win-stat-sub">Active session volume</div>
                    </div>

                    <div className="win-stat-card">
                      <div className="win-stat-header">
                        <span>Speaking Speed</span>
                        <span className="win-stat-icon">🎙️</span>
                      </div>
                      <div className="win-stat-val">
                        {stats?.avg_wpm || 0}{" "}
                        <span style={{ fontSize: "13px", fontWeight: 500 }}>WPM</span>
                      </div>
                      <div className="win-stat-sub">From actual speaking time</div>
                    </div>

                    <div className="win-stat-card">
                      <div className="win-stat-header">
                        <span>Time Saved</span>
                        <span className="win-stat-icon">⏳</span>
                      </div>
                      <div className="win-stat-val accent">
                        {stats?.time_saved_mins || 0}{" "}
                        <span style={{ fontSize: "13px", fontWeight: 500 }}>mins</span>
                      </div>
                      <div className="win-stat-sub">Estimated vs 40 WPM typing</div>
                    </div>
                  </div>

                  {/* Real 7-Day Velocity Chart */}
                  <div className="win-chart-card">
                    <div className="win-chart-header">
                      <span className="win-chart-title">7-Day Voice Volume</span>
                      <span className="win-chart-legend">Words per day (real calendar dates)</span>
                    </div>
                    <div className="win-chart-bars">
                      {stats?.daily_activity &&
                        stats.daily_activity.map((d) => {
                          const maxW = Math.max(
                            ...stats.daily_activity.map((item) => item.words),
                            50,
                          );
                          const heightPercent = Math.min(
                            100,
                            Math.max(12, Math.round((d.words / maxW) * 100)),
                          );
                          return (
                            <div key={d.day} className="win-bar-col" title={`${d.day}: ${d.words} words`}>
                              <div
                                className={`win-bar-fill ${d.is_today ? "active" : ""}`}
                                style={{ height: `${heightPercent}%` }}
                              />
                              <span className={`win-bar-label ${d.is_today ? "active" : ""}`}>{d.day}</span>
                            </div>
                          );
                        })}
                    </div>
                  </div>

                  {/* Today's Audio Usage Meter (Section 4.3) */}
                  <div className="win-usage-card">
                    <div className="win-usage-header">
                      <span style={{ fontWeight: 600, color: "#fff" }}>Today's Audio Usage</span>
                      <span style={{ color: "var(--win-text-tertiary)" }}>
                        {((stats?.today_audio_seconds || 0) / 60).toFixed(1)} mins today
                      </span>
                    </div>
                    <div className="win-meter-bg">
                      <div
                        className="win-meter-fill"
                        style={{
                          width: `${Math.min(100, Math.round(((stats?.today_audio_seconds || 0) / 3600) * 100))}%`,
                        }}
                      />
                    </div>
                  </div>

                  {/* 2-Column Split: Top Apps Breakdown + Recent Transcriptions */}
                  <div className="win-split-grid">
                    {/* Top Apps */}
                    <div className="win-split-card">
                      <div className="win-split-header">
                        <span className="win-split-title">Top Active Applications</span>
                        <span style={{ fontSize: "11px", color: "var(--win-text-tertiary)" }}>By usage</span>
                      </div>
                      <div className="win-apps-list">
                        {stats?.top_apps && stats.top_apps.length > 0 ? (
                          stats.top_apps.map(([appName, count]) => {
                            const pct = Math.round(
                              (count / Math.max(stats.total_dictations, 1)) * 100,
                            );
                            return (
                              <div key={appName} className="win-app-row">
                                <div className="win-app-meta">
                                  <span className="win-app-name">{appName}</span>
                                  <span className="win-app-count">{count} dictations</span>
                                </div>
                                <div className="win-app-bar-bg">
                                  <div className="win-app-bar-fill" style={{ width: `${pct}%` }} />
                                </div>
                              </div>
                            );
                          })
                        ) : (
                          <div style={{ color: "var(--win-text-tertiary)", fontSize: "12px", padding: "10px 0" }}>
                            Dictate into any app to see app tracking breakdown.
                          </div>
                        )}
                      </div>
                    </div>

                    {/* Recent Transcriptions */}
                    <div className="win-split-card">
                      <div className="win-split-header">
                        <span className="win-split-title">Recent Transcriptions</span>
                        <button className="win-split-link" onClick={() => setActiveTab("history")}>
                          View all →
                        </button>
                      </div>
                      <div className="win-recent-list">
                        {history.slice(0, 3).map((item) => (
                          <div key={item.id} className="win-recent-item">
                            <span className="win-recent-text" title={item.text}>
                              {item.text}
                            </span>
                            <div className="win-recent-meta">
                              <span style={{ fontSize: "10.5px", color: "var(--win-text-tertiary)" }}>
                                {item.word_count}w
                              </span>
                              <button
                                className="win-btn-copy"
                                onClick={() => handleCopyHistory(item)}
                              >
                                {copiedId === item.id ? "✓" : "Copy"}
                              </button>
                            </div>
                          </div>
                        ))}
                        {history.length === 0 && (
                          <div style={{ color: "var(--win-text-tertiary)", fontSize: "12px", padding: "10px 0" }}>
                            No transcriptions yet. Press your hotkey to start speaking!
                          </div>
                        )}
                      </div>
                    </div>
                  </div>
                </>
              )}
            </div>
          )}

          {/* TAB 1: DICTATION */}
          {activeTab === "dictation" && (
            <div className="win-pane">
              <div className="win-pane-header">
                <h2>Voice Dictation & Hotkeys</h2>
                <p>Configure custom shortcuts, activation modes, and hold threshold.</p>
              </div>

              {/* Mode Selection */}
              <div className="win-card">
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Activation Mode</h3>
                    <p className="win-card-desc">
                      Hold mode records while pressed. Toggle mode starts on first press and stops on second press.
                    </p>
                  </div>
                  <div className="win-toggle-group">
                    <button
                      className={`win-toggle-btn ${settings.mode === "hold" ? "active" : ""}`}
                      onClick={() => updateSetting("mode", "hold")}
                    >
                      Hold Mode
                    </button>
                    <button
                      className={`win-toggle-btn ${settings.mode === "toggle" ? "active" : ""}`}
                      onClick={() => updateSetting("mode", "toggle")}
                    >
                      Toggle Mode
                    </button>
                  </div>
                </div>

                <div className="win-divider" />

                {/* Hotkey Preset Config */}
                <div className="win-card-row vertical">
                  <div>
                    <h3 className="win-card-title">Hotkey Preset</h3>
                    <p className="win-card-desc">
                      Every shortcut has trade-offs. If you type, scroll or switch windows while speaking, prefer Toggle and release the keys after starting.
                    </p>
                  </div>

                  <div className="win-presets-grid">
                    {HOTKEY_PRESETS.map((preset) => {
                      const isSelected = (settings.hotkey_preset ?? 1) === preset.id;
                      return (
                        <div
                          key={preset.id}
                          className={`win-preset-card ${isSelected ? "selected" : ""}`}
                          onClick={() => updateSetting("hotkey_preset", preset.id)}
                        >
                          <div className="win-preset-header">
                            <div className="win-preset-radio">
                              <div className={`radio-dot ${isSelected ? "active" : ""}`} />
                            </div>
                            <span className="win-preset-name">{preset.name}</span>
                            <span className="win-preset-badge">{preset.keysLabel}</span>
                          </div>
                          <div className="win-preset-desc">{preset.description}</div>
                        </div>
                      );
                    })}
                  </div>
                </div>

                <div className="win-divider" />

                {/* Minimum Hold Time Slider (Section 4.4) */}
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Minimum Hold Time (Tap Threshold)</h3>
                    <p className="win-card-desc">
                      In Hold mode, taps shorter than this are ignored to prevent accidental triggers (no pill, no API call).
                    </p>
                  </div>
                  <div className="win-slider-wrap">
                    <input
                      type="range"
                      min="100"
                      max="600"
                      step="25"
                      value={settings.minimum_hold_time_ms}
                      onChange={(e) => updateSetting("minimum_hold_time_ms", Number(e.target.value))}
                      className="win-range"
                      style={{
                        background: `linear-gradient(to right, #FFD505 0%, #FFD505 ${((settings.minimum_hold_time_ms - 100) / 500) * 100}%, rgba(255, 255, 255, 0.15) ${((settings.minimum_hold_time_ms - 100) / 500) * 100}%, rgba(255, 255, 255, 0.15) 100%)`,
                      }}
                    />
                    <span className="win-slider-val">{settings.minimum_hold_time_ms} ms</span>
                  </div>
                </div>

                <div className="win-divider" />

                <div style={{ display: "flex", justifyContent: "flex-end" }}>
                  <button className="win-btn-secondary small" onClick={handleResetHotkeys}>
                    Reset Shortcuts to Default
                  </button>
                </div>
              </div>

              <div className="win-card">
                <h3 className="win-card-title">Physical Fn key</h3>
                <p className="win-card-desc">This is the Fn key beside Windows, not F1–F12. If your keyboard handles Fn internally, Windows may not send a standalone key event.</p>
                <button className="win-btn-secondary small"
                  onClick={() => {
                    clearTimeout(fnTimer.current);
                    setFnCheck("Press and release just the bottom-row Fn key now.");
                    fnTimer.current = setTimeout(() => {
                      setFnCheck("No standalone Fn event reached this check. This does not rule out a manufacturer-specific signal.");
                    }, 5000);
                  }}
                  onKeyDown={(event) => {
                    if (event.key !== "Fn" || fnCheck !== "Press and release just the bottom-row Fn key now.") return;
                    clearTimeout(fnTimer.current);
                    setFnCheck("A standalone Fn event reached Settings. Global shortcut binding is not yet verified for this keyboard.");
                  }}>Check physical Fn</button>
                {fnCheck && <p role="status" className="win-card-desc">{fnCheck}</p>}
              </div>

              {/* Sandbox Tester */}
              <div className="win-card">
                <div className="win-card-header-action">
                  <div>
                    <h3 className="win-card-title">Voice Dictation Sandbox</h3>
                    <p className="win-card-desc">
                      Use your shortcut to preview your latest dictation here. To test auto-paste, use a text field in another app.
                    </p>
                  </div>
                </div>

                <div className="win-sandbox-wrap">
                  {!persistentHistory && <div role="status" className="win-info-card">Local storage is unavailable. Dictation works, but history and stats are temporary until you restart and storage is available.</div>}
                  {!hasKey && (
                    <div style={{ marginBottom: "12px", padding: "10px 14px", background: "rgba(255, 213, 5, 0.08)", border: "1px solid rgba(255, 213, 5, 0.35)", borderRadius: "8px", fontSize: "13px", color: "#FFD505", display: "flex", justifyContent: "space-between", alignItems: "center", gap: "10px" }}>
                      <span>⚠️ <strong>Groq API key required:</strong> Please add your API key in the Groq API Key tab to enable voice dictation.</span>
                      <button className="win-btn-primary small" onClick={() => setActiveTab("api_key")} style={{ padding: "4px 12px", fontSize: "11px", whiteSpace: "nowrap" }}>Add Key</button>
                    </div>
                  )}
                  <textarea
                    className="win-sandbox-textarea custom-scrollbar"
                    rows={4}
                    placeholder={`${settings.mode === "hold" ? "Hold" : "Press"} ${activeHotkeyDisplay} and speak... Your transcribed text will appear here.`}
                    value={testDictationText}
                    onChange={(e) => setTestDictationText(e.target.value)}
                  />
                  <div className="win-sandbox-footer">
                    <span className="win-words-count">
                      {testDictationText.trim() ? testDictationText.trim().split(/\s+/).length : 0} words
                    </span>
                    <button
                      className="win-btn-secondary small"
                      onClick={() => setTestDictationText("")}
                    >
                      Clear
                    </button>
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* TAB 2: API KEY */}
          {activeTab === "api_key" && (
            <div className="win-pane">
              <div className="win-pane-header">
                <h2>Groq API Key</h2>
                <p>Spitit sends submitted recordings directly to Groq for transcription. Some presets also send the transcript to Groq for language conversion or formatting.</p>
              </div>

              <div className="win-card">
                <div className="win-form-group">
                  <label className="win-label" htmlFor="groq-api-key">Groq Cloud API Key</label>
                  <div className="win-input-wrap">
                    <input
                      id="groq-api-key"
                      type={showKey ? "text" : "password"}
                      className="win-input"
                      placeholder={hasKey ? "Key saved · enter a replacement" : "gsk_…"}
                      autoComplete="off" spellCheck={false}
                      value={revealedKey || apiKey}
                      readOnly={Boolean(revealedKey)}
                      onChange={(e) => setApiKey(e.target.value)}
                    />
                    <button
                      className="win-input-action"
                      onClick={() => void toggleKeyVisibility()}
                      disabled={revealingKey || (!hasKey && !apiKey)}
                      title={showKey ? "Hide key" : "Show key"}
                    >
                      {revealingKey ? "Opening…" : showKey ? "Hide" : "Show"}
                    </button>
                  </div>
                  <span className="win-hint">
                    The saved key is encrypted for this Windows user. Show reveals it here for 15 seconds or until Settings loses focus. Hide it to enter a replacement.
                  </span>
                </div>

                {keyStatus && (
                  <div role="status" className={`win-status-box ${keyStatusType}`}>
                    <span className="win-box-icon">
                      {keyStatusType === "success" && "✓"}
                      {keyStatusType === "error" && "✕"}
                      {keyStatusType === "testing" && "⟳"}
                      {keyStatusType === "idle" && "ℹ"}
                    </span>
                    <span className="win-box-text">{keyStatus}</span>
                  </div>
                )}

                <div className="win-card-actions">
                  <button className="win-btn-secondary" onClick={handleTestKey}>
                    Test Connection
                  </button>
                  <button className="win-btn-primary" disabled={!apiKey.trim()} onClick={handleSaveKey}>
                    Save API Key
                  </button>
                  {hasKey && <button className="win-btn-secondary" onClick={handleRemoveKey}>Remove saved key</button>}
                </div>
              </div>

              <div className="win-info-card">
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "flex-start", gap: "12px", flexWrap: "wrap" }}>
                  <div>
                    <h4>Bring Your Own Key (Free Groq Key):</h4>
                    <p style={{ margin: "6px 0 0 0" }}>
                      1. Visit <strong>console.groq.com</strong> (free sign-up, no credit card required).<br />
                      2. Under <strong>API Keys</strong>, create a key.<br />
                      3. Paste it above and click <strong>Save API Key</strong>.
                    </p>
                  </div>
                  <button
                    type="button"
                    className="win-btn-secondary small"
                    onClick={() => openWindowsSettings(GROQ_KEYS_URL)}
                    style={{ whiteSpace: "nowrap", alignSelf: "center" }}
                  >
                    Open console.groq.com ↗
                  </button>
                </div>
              </div>

              <div className="win-info-card" style={{ marginTop: "12px", borderLeft: "3px solid #FFD505" }}>
                <h4>Testing Voice Dictation:</h4>
                <p>
                  1. Once your API key is saved, switch to any application (e.g., Windows Notepad) or open the <strong>Dictation Sandbox</strong> tab.<br />
                  2. Press and hold your shortcut: <strong>{activeHotkeyDisplay}</strong>.<br />
                  3. Speak clearly, then release the keys. Your spoken words will transcribe and paste automatically.
                </p>
              </div>
            </div>
          )}

          {/* TAB 3: LANGUAGE */}
          {activeTab === "language" && (
            <div className="win-pane">
              <div className="win-pane-header">
                <h2>Language & AI Normalization</h2>
                <p>Choose the text preset for your next dictation.</p>
              </div>

              <div className="win-card">
                <div className="win-radio-grid">
                  {DICTATION_PRESETS.map((l) => (
                    <div
                      key={l.id}
                      className={`win-radio-card ${settings.language === l.id ? "selected" : ""}`}
                      onClick={() => updateSetting("language", l.id)}
                    >
                      <div className="win-radio-header">
                        <span className="win-radio-title">{l.name}</span>
                        {settings.language === l.id && <span className="win-radio-check">✓</span>}
                      </div>
                      <span className="win-radio-desc">{l.desc}</span>
                    </div>
                  ))}
                </div>
              </div>

            </div>
          )}

          {/* TAB 4: SOUND & PILL */}
          {activeTab === "sound" && (
            <div className="win-pane">
              <div className="win-pane-header">
                <h2>Sound & Pill Aesthetics</h2>
                <p>Configure audio feedback and rotating edge light animations.</p>
              </div>

              <div className="win-card">
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Quiet Voice</h3>
                    <p className="win-card-desc">Helps capture softer speech. Synced with the tray; applies to your next recording.</p>
                    {quietSaveError && <p className="win-card-desc" role="alert">Couldn’t save Quiet Voice. Try again.</p>}
                  </div>
                  <label className="win-switch">
                    <input type="checkbox" aria-label="Quiet Voice" checked={settings.quiet_voice}
                      disabled={quietSaving} onChange={(e) => changeQuietVoice(e.target.checked)} />
                    <span className="win-slider" />
                  </label>
                </div>
                <div className="win-divider" />

                {/* Completion Sound Toggle */}
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Completion & Start Sound</h3>
                    <p className="win-card-desc">Play soft chimes on recording start and completion.</p>
                  </div>
                  <label className="win-switch">
                    <input
                      type="checkbox"
                      checked={settings.play_sound}
                      onChange={(e) => updateSetting("play_sound", e.target.checked)}
                    />
                    <span className="win-slider" />
                  </label>
                </div>

                <div className="win-divider" />

                {/* Chime Volume */}
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Chime Volume</h3>
                    <p className="win-card-desc">Adjust audio volume level for feedback sounds.</p>
                  </div>
                  <div className="win-slider-wrap">
                    <input
                      type="range"
                      min="0"
                      max="100"
                      value={settings.sound_volume}
                      onChange={(e) => updateSetting("sound_volume", Number(e.target.value))}
                      className="win-range"
                      style={{
                        background: `linear-gradient(to right, #FFD505 0%, #FFD505 ${settings.sound_volume}%, rgba(255, 255, 255, 0.15) ${settings.sound_volume}%, rgba(255, 255, 255, 0.15) 100%)`,
                      }}
                    />
                    <span className="win-slider-val">{settings.sound_volume}%</span>
                    <button
                      className="win-btn-secondary small"
                      onClick={() => {
                        try {
                          const a = new Audio("/sound/done.wav");
                          a.volume = settings.sound_volume / 100;
                          a.play();
                        } catch {}
                      }}
                    >
                      Preview
                    </button>
                  </div>
                </div>

                <div className="win-divider" />

                {/* Pill Edge Animation Toggle (Section 4.1) */}
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Pill Edge Animation</h3>
                    <p className="win-card-desc">
                      Show rotating light beam around the pill border while recording.
                    </p>
                  </div>
                  <label className="win-switch">
                    <input
                      type="checkbox"
                      checked={settings.pill_edge_animation}
                      onChange={(e) => updateSetting("pill_edge_animation", e.target.checked)}
                    />
                    <span className="win-slider" />
                  </label>
                </div>

                <div className="win-divider" />

                {/* Reset Pill Position Button (Section 3.2) */}
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Reset Pill Position</h3>
                    <p className="win-card-desc">
                      Center the floating pill at bottom-center of active monitor.
                    </p>
                  </div>
                  <button
                    className="win-btn-secondary small"
                    onClick={() => invoke("reset_pill_position").catch(() => {})}
                  >
                    Reset Position
                  </button>
                </div>
              </div>
            </div>
          )}

          {/* TAB 5: HISTORY & PRIVACY */}
          {activeTab === "history" && (
            <div className="win-pane">
              <div className="win-pane-header">
                <h2>History & Privacy (SQLite)</h2>
                <p>Decoupled text history and anonymous usage stats storage.</p>
              </div>

              <div className="win-card">
                {/* Save History Toggle (Section 4.8 A) */}
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Save Text History (Max 500)</h3>
                    <p className="win-card-desc">
                      When turned off, transcript text is never saved to disk and stays only in clipboard.
                    </p>
                  </div>
                  <label className="win-switch">
                    <input
                      type="checkbox"
                      checked={settings.save_history}
                      onChange={(e) => updateSetting("save_history", e.target.checked)}
                    />
                    <span className="win-slider" />
                  </label>
                </div>

                <div className="win-divider" />

                {/* Keep Stats Toggle (Section 4.8 B) */}
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Keep Usage Stats (Numbers Only)</h3>
                    <p className="win-card-desc">
                      Stores word counts and durations to power the dashboard. Never stores words or text.
                    </p>
                  </div>
                  <label className="win-switch">
                    <input
                      type="checkbox"
                      checked={settings.keep_stats}
                      onChange={(e) => updateSetting("keep_stats", e.target.checked)}
                    />
                    <span className="win-slider" />
                  </label>
                </div>

                <div className="win-divider" />

                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Database Management</h3>
                    <p className="win-card-desc">Clear local text history or reset anonymous usage metrics.</p>
                  </div>
                  <div style={{ display: "flex", gap: 8 }}>
                    <button className="win-btn-secondary small danger" onClick={handleClearHistory}>
                      Clear Text History
                    </button>
                    <button className="win-btn-secondary small" onClick={handleResetStats}>
                      Reset Stats
                    </button>
                  </div>
                </div>
              </div>

              {/* Search & List */}
              <div className="win-card">
                <div className="win-history-toolbar">
                  <input
                    type="text"
                    className="win-search-input"
                    placeholder="Search transcripts..."
                    value={historySearch}
                    onChange={(e) => {
                      setHistorySearch(e.target.value);
                      loadHistory(e.target.value);
                    }}
                  />
                  <span className="win-history-counter">{history.length} items</span>
                </div>

                <div className="win-history-list custom-scrollbar">
                  {history.length === 0 ? (
                    <div className="win-empty-history">
                      <p>
                        {settings.save_history
                          ? "No transcript history recorded yet. Hold your shortcut to speak anywhere."
                          : "History saving is disabled. Transcripts go directly into clipboard."}
                      </p>
                    </div>
                  ) : (
                    history.map((item) => (
                      <div key={item.id} className="win-history-item">
                        <div className="win-history-content">
                          <p className="win-history-text">{item.text}</p>
                          <div className="win-history-meta">
                            {item.app_name && (
                              <>
                                <span className="win-hist-app-tag">{item.app_name}</span>
                                <span>•</span>
                              </>
                            )}
                            <span>{item.word_count} words</span>
                            {item.wpm > 0 && (
                              <>
                                <span>•</span>
                                <span className="win-hist-wpm-tag">{item.wpm} WPM</span>
                              </>
                            )}
                            <span>•</span>
                            <span>{item.formatted_date}</span>
                          </div>
                        </div>
                        <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
                          <button
                            className="win-btn-copy"
                            onClick={() => handleCopyHistory(item)}
                            title="Copy to clipboard"
                          >
                            {copiedId === item.id ? "Copied! ✓" : "Copy"}
                          </button>
                          <button
                            className="win-btn-secondary small"
                            onClick={() => handleDeleteHistoryItem(item.id)}
                            title="Delete entry"
                            style={{ padding: "4px 8px" }}
                          >
                            ✕
                          </button>
                        </div>
                      </div>
                    ))
                  )}
                </div>
              </div>
            </div>
          )}

          {/* TAB 6: SYSTEM */}
          {activeTab === "system" && (
            <div className="win-pane">
              <div className="win-pane-header">
                <h2>System & Integrations</h2>
                <p>Configure startup behavior, auto-paste, and microphone devices.</p>
                <div className="win-card-actions">
                  <button className="win-btn-secondary small" onClick={() => openWindowsSettings(PRIVACY_URL)}>Privacy policy</button>
                  <button className="win-btn-secondary small" onClick={() => invoke("open_onboarding").catch(() => {})}>Setup guide</button>
                </div>
              </div>

              <div className="win-card">
                {/* Startup with Windows */}
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Launch on Windows Startup</h3>
                    <p className="win-card-desc">{canAutostart ? "Opt in to start Spitit in the tray when you sign in." : "Not available in the Microsoft Store package."}</p>
                    {startupError && <p className="win-card-desc" role="alert">Couldn’t change Windows startup.</p>}
                  </div>
                  <label className="win-switch">
                    <input
                      type="checkbox"
                      checked={canAutostart && settings.start_with_windows}
                      disabled={!canAutostart}
                      onChange={(e) => {
                        setStartupError(false);
                        invoke("set_autostart_enabled", { enabled: e.target.checked }).catch(() => setStartupError(true));
                      }}
                    />
                    <span className="win-slider" />
                  </label>
                </div>

                <div className="win-divider" />

                {/* Auto-Paste */}
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Auto-Paste into Active App</h3>
                    <p className="win-card-desc">Paste into the original window if it is still active. Otherwise, copy the text for manual paste.</p>
                  </div>
                  <label className="win-switch">
                    <input
                      type="checkbox"
                      checked={settings.auto_paste}
                      onChange={(e) => updateSetting("auto_paste", e.target.checked)}
                    />
                    <span className="win-slider" />
                  </label>
                </div>

                <div className="win-divider" />


                {/* Windows Clipboard History Status Check */}
                <div className="win-card-row">
                  <div>
                    <h3 className="win-card-title">Windows Clipboard History (Win+V)</h3>
                    <p className="win-card-desc">
                      Status:{" "}
                      <strong style={{ color: isClipHistoryOn ? "#34c759" : "#ff9f0a" }}>
                        {isClipHistoryOn ? "Enabled" : "Disabled in Windows"}
                      </strong>
                    </p>
                  </div>
                  <button
                    className="win-btn-secondary small"
                    onClick={() => openWindowsSettings("ms-settings:clipboard")}
                  >
                    Configure in Windows Settings
                  </button>
                </div>

                <div className="win-divider" />

                {/* Microphone Selection & Live Test */}
                <div className="win-card-row vertical">
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <div>
                      <h3 className="win-card-title">Microphone Device</h3>
                      <p className="win-card-desc">Prefer the built-in mic, follow Windows, or select another input. Quiet Voice is in the tray and Sound settings.</p>
                    </div>
                    <button
                      className="win-btn-secondary small"
                      onClick={() => openWindowsSettings("ms-settings:sound")}
                    >
                      Windows Sound Settings
                    </button>
                  </div>

                  <select
                    className="win-select"
                    value={settings.microphone_device}
                    onChange={(e) => updateSetting("microphone_device", e.target.value)}
                    style={{ marginTop: 8 }}
                  >
                    <option value="Built-in mic (preferred)">Built-in mic (preferred)</option>
                    <option value="System default">System default</option>
                    {micList.map((m) => (
                      <option key={m.name} value={m.name}>
                        {m.name} {m.is_default ? "(Default)" : ""}
                      </option>
                    ))}
                  </select>

                  <div style={{ marginTop: 12 }}>
                    <div style={{ fontSize: "11.5px", color: "var(--win-text-secondary)", marginBottom: 6 }}>
                      Microphone Live Input Meter:
                    </div>
                    <div className="win-meter-bg">
                      <div
                        className="win-meter-fill"
                        style={{ width: `${Math.round(liveMicLevel * 100)}%` }}
                      />
                    </div>
                  </div>
                </div>


              </div>
            </div>
          )}
        </main>
      </div>
    </div>
  );
}
