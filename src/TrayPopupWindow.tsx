import { QUICK_PRESETS, presetName } from "./dictationPresets";
import { useState, useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./components/TrayPopup.css";

interface TrayPreferences {
  language: string;
  quiet_voice: boolean;
}

export default function TrayPopupWindow() {
  const [prefs, setPrefs] = useState<TrayPreferences | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [visible, setVisible] = useState(false);
  const refreshVersion = useRef(0);
  const writeInProgress = useRef(false);

  const refreshPreferences = async () => {
    if (writeInProgress.current) return;
    const version = ++refreshVersion.current;
    try {
      const current = await invoke<TrayPreferences>("get_tray_preferences");
      if (version === refreshVersion.current) {
        setPrefs(current);
        setError("");
      }
    } catch {
      if (version === refreshVersion.current) setError("Couldn’t load preferences. Reopen the menu to try again.");
    }
  };

  useEffect(() => {
    const t = setTimeout(() => setVisible(true), 10);
    const subscription = listen<TrayPreferences>("settings_updated", ({ payload }) => {
      // Discard a potentially older read that started before this event.
      ++refreshVersion.current;
      setPrefs(payload);
    });
    // A hidden popup stays mounted, so also reload on each open/focus.
    window.addEventListener("focus", refreshPreferences);
    subscription.then(refreshPreferences, refreshPreferences);

    const onBlur = () => {
      invoke("hide_tray_popup").catch(() => {});
    };
    window.addEventListener("blur", onBlur);

    return () => {
      clearTimeout(t);
      ++refreshVersion.current;
      subscription.then((unlisten) => unlisten(), () => {});
      window.removeEventListener("focus", refreshPreferences);
      window.removeEventListener("blur", onBlur);
    };
  }, []);

  const savePreference = async (command: string, args: { language: string } | { quietVoice: boolean }) => {
    if (writeInProgress.current) return;
    writeInProgress.current = true;
    ++refreshVersion.current;
    setSaving(true);
    setError("");
    try {
      // Use the persisted response rather than relying on an event to update the checkmark.
      const confirmed = await invoke<TrayPreferences>(command, args);
      setPrefs(confirmed);
    } catch {
      setError("Couldn’t save that change. Please try again.");
    } finally {
      writeInProgress.current = false;
      setSaving(false);
    }
  };

  const handleOpenSettings = async () => {
    await invoke("hide_tray_popup").catch(() => {});
    await invoke("open_settings_window").catch(() => {});
  };

  const handleQuit = async () => {
    await invoke("exit_app").catch(() => {});
  };

  const language = prefs?.language;
  const quietVoice = prefs?.quiet_voice ?? false;
  const controlsDisabled = !prefs || saving;

  return (
    <div className="tp-root">
      <div className={`tp-card ${visible ? "tp-card--visible" : ""}`}>

        {/* ── Header ── */}
        <div className="tp-header">
          <div className="tp-brand">
            <div className="tp-brand-dot" />
            <span className="tp-brand-name">Spitit</span>
          </div>
          <div className="tp-status-badge">
            <span className="tp-status-dot" />
            Ready
          </div>
        </div>

        <div className="tp-section-label">Preset{language && !QUICK_PRESETS.some((p) => p.id === language) ? ` · ${presetName(language)}` : ""}</div>
        {QUICK_PRESETS.map((preset) => (
          <button key={preset.id} className={`tp-item ${language === preset.id ? "tp-item--active" : ""}`}
            aria-pressed={language === preset.id} disabled={controlsDisabled}
            onClick={() => savePreference("set_app_language", { language: preset.id })}>
            <span className="tp-item-left"><span className="tp-item-label">{preset.name}</span></span>
            {language === preset.id && <span className="tp-check" aria-hidden="true">✓</span>}
          </button>
        ))}
        <div className="tp-sep" />
        <div className="tp-section-label">Microphone</div>
        <button className={`tp-item ${quietVoice ? "tp-item--active" : ""}`} aria-pressed={quietVoice} disabled={controlsDisabled}
          onClick={() => savePreference("set_quiet_voice", { quietVoice: !quietVoice })}>
          <span className="tp-item-left"><span className="tp-item-label">Quiet Voice</span></span>
          <span className="tp-item-sub">{!prefs ? "—" : quietVoice ? "On" : "Off"}</span>
        </button>
        <div className="tp-sep" />

        {error && <div className="tp-error" role="alert">{error}</div>}

        {/* ── Actions ── */}
        <button className="tp-item" onClick={handleOpenSettings}>
          <span className="tp-item-left">
            <span className="tp-item-ico">
              {/* Settings gear */}
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
                <path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/>
                <circle cx="12" cy="12" r="3"/>
              </svg>
            </span>
            <span className="tp-item-label">Settings</span>
          </span>
        </button>

        <button className="tp-item tp-item--danger" onClick={handleQuit}>
          <span className="tp-item-left">
            <span className="tp-item-ico">
              {/* Power / quit */}
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
                <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/>
                <polyline points="16 17 21 12 16 7"/>
                <line x1="21" y1="12" x2="9" y2="12"/>
              </svg>
            </span>
            <span className="tp-item-label">Quit Spitit</span>
          </span>
        </button>

      </div>
    </div>
  );
}
