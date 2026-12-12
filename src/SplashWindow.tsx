import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { version } from "../package.json";
import { GROQ_KEYS_URL, PRIVACY_URL } from "./projectLinks";
import icon from "./assets/icon.svg";
import "./SplashWindow.css";

type Settings = { microphone_device: string; mode: "hold" | "toggle"; hotkey_preset: number };
type Shortcut = { id: number; name: string; keys_label: string };
const steps = ["Groq key", "Microphone", "Try dictation"];
const getMessage = (err: unknown) => String(err).replace(/^ERR_[A-Z_]+:\s*/, "");
const practiceErrors: Record<string, string> = {
  ERR_NO_SPEECH: "No speech was heard. Speak a short sentence before stopping the test.",
  ERR_NO_API_KEY: "Go back and add a Groq key before trying dictation.",
  ERR_INVALID_KEY: "Groq rejected the saved key. Go back and verify a replacement.",
  ERR_RATE_LIMIT: "Groq is rate limiting requests. Wait briefly before trying again.",
  ERR_NETWORK: "Couldn’t reach Groq. Check your connection and try again.",
  ERR_TIMEOUT: "Groq didn’t respond in time. Try again when your connection is stable.",
};
type PracticePhase = "idle" | "starting" | "button" | "shortcut" | "processing";

export default function SplashWindow() {
  const [step, setStep] = useState(0);
  const [busy, setBusy] = useState(false);
  const [key, setKey] = useState("");
  const [hasKey, setHasKey] = useState(false);
  const [mic, setMic] = useState("Built-in mic (preferred)");
  const [mics, setMics] = useState<string[]>([]);
  const [micNotice, setMicNotice] = useState("");
  const [mode, setMode] = useState<Settings["mode"]>("hold");
  const [shortcut, setShortcut] = useState(1);
  const [shortcuts, setShortcuts] = useState<Shortcut[]>([]);
  const [message, setMessage] = useState("");
  const [preview, setPreview] = useState("");
  const [practice, setPractice] = useState<PracticePhase>("idle");
  const trying = practice !== "idle";
  const heading = useRef<HTMLHeadingElement>(null);
  const sample = useRef<HTMLTextAreaElement>(null);

  const refreshMic = async () => {
    setMicNotice("");
    const [access, inputs] = await Promise.allSettled([
      invoke("onboarding_mic_access"), invoke<{ name: string }[]>("list_mics"),
    ]);
    if (inputs.status === "fulfilled") setMics(inputs.value.map(({ name }) => name));
    if (access.status === "rejected") setMicNotice(getMessage(access.reason));
    else if (inputs.status !== "fulfilled" || inputs.value.length === 0) setMicNotice("Windows did not list an input. Connect a microphone or check Sound settings.");
    else setMicNotice("Windows lists a microphone. The practice step will check that it can record.");
  };

  useEffect(() => {
    const load = () => {
      setStep(0); setMessage(""); setKey(""); setPreview(""); setPractice("idle");
      invoke<boolean>("has_api_key").then(setHasKey).catch(() => {});
      invoke<Settings>("get_all_settings").then((s) => { setMic(s.microphone_device); setMode(s.mode); setShortcut(s.hotkey_preset); }).catch(() => {});
      invoke<Shortcut[]>("get_hotkey_presets").then(setShortcuts).catch(() => {});
    };
    load();
    const restart = listen("onboarding_opened", load);
    const transcript = listen<string>("onboarding_transcript", ({ payload }) => { setPreview(payload); setMessage(""); setPractice("idle"); });
    const state = listen<string>("onboarding_capture_state", ({ payload }) => {
      if (payload === "recording:button" || payload === "recording:shortcut") {
        setPreview(""); setMessage(""); setPractice(payload === "recording:button" ? "button" : "shortcut");
      } else if (payload === "processing") setPractice("processing");
      else {
        setPractice("idle");
        if (payload.startsWith("error:")) {
          const detail = payload.slice(6);
          const code = detail.split(":", 1)[0];
          setMessage(practiceErrors[code] ?? (detail.includes(":") ? getMessage(detail) : "The practice test couldn’t finish. Check the pill and try again."));
        } else if (payload === "short_tap") setMessage("Hold both keys while you speak, or click Record test instead.");
      }
    });
    return () => { for (const sub of [restart, transcript, state]) sub.then((off) => off()).catch(() => {}); };
  }, []);
  useEffect(() => { heading.current?.focus(); if (step === 1) void refreshMic(); }, [step]);
  useEffect(() => {
    if (step !== 1) return;
    const onFocus = () => void refreshMic();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [step]);

  const task = async (job: () => Promise<void>) => {
    setBusy(true); setMessage("");
    try { await job(); } catch (err) { setMessage(getMessage(err)); }
    finally { setBusy(false); }
  };
  const open = (uri: string) => void invoke("open_windows_settings", { uri }).catch((err) => setMessage(getMessage(err)));
  const finish = () => void task(() => invoke("finish_onboarding"));
  const saveOptions = () => invoke<void>("save_onboarding_options", { microphone: mic, mode, hotkeyPreset: shortcut });
  const next = () => void task(async () => {
    if (step === 0) {
      if (key.trim()) {
        await invoke("test_api_key", { apiKey: key.trim() });
        await invoke("save_api_key", { apiKey: key.trim() });
        setHasKey(true); setKey("");
      }
      setStep(1);
    } else if (step === 1) {
      await saveOptions(); setStep(2);
    }
  });
  const selectShortcut = (newMode: Settings["mode"], newShortcut: number) => void task(async () => {
    await invoke("save_onboarding_options", { microphone: mic, mode: newMode, hotkeyPreset: newShortcut });
    setMode(newMode); setShortcut(newShortcut);
    sample.current?.focus({ preventScroll: true });
  });
  const recordTest = (record: boolean) => {
    setMessage("");
    if (record) setPractice("starting");
    invoke("onboarding_recording", { record }).catch((err) => {
      setPractice("idle"); setMessage(getMessage(err));
    });
  };
  const shortcutLabel = shortcuts.find((item) => item.id === shortcut)?.keys_label ?? "Left Alt + Left Shift";

  return <main className="onboard-shell">
    <header className="onboard-brand"><img src={icon} alt="" /> <strong>Spitit</strong><span>v{version}</span></header>
    <ol className="onboard-steps" aria-label="Setup progress">{steps.map((name, i) => <li key={name} aria-current={i === step ? "step" : undefined} className={i < step ? "complete" : ""}><span>{i < step ? "✓" : i + 1}</span>{name}</li>)}</ol>
    <section className="onboard-content" aria-busy={busy}>
      {step === 0 && <>
        <p className="onboard-kicker">WELCOME TO SPITIT</p><h1 ref={heading} tabIndex={-1}>Speak. See it typed.</h1>
        <p>Hold or tap your shortcut to dictate into the app you’re already using. Connect a Groq key to get started.</p>
        <div className="onboard-note">When you submit a recording, audio goes directly to Groq. Formatting and language conversion may also send the transcript. New installs don’t save local history by default. <button className="onboard-link" onClick={() => open(PRIVACY_URL)}>Privacy policy ↗</button></div>
        <label htmlFor="setup-key">Groq API key</label>
        <input id="setup-key" type="password" autoComplete="off" spellCheck={false} value={key} onChange={(e) => setKey(e.target.value)} placeholder={hasKey ? "A key is already saved" : "gsk_…"} />
        <button className="onboard-link" onClick={() => open(GROQ_KEYS_URL)}>Get a Groq key ↗</button>
      </>}
      {step === 1 && <>
        <p className="onboard-kicker">YOUR INPUT</p><h1 ref={heading} tabIndex={-1}>Set up your microphone.</h1>
        <p>The microphone activates when you start a dictation, not while Spitit sits in the tray.</p>
        <label htmlFor="setup-mic">Microphone</label>
        <select id="setup-mic" value={mic} onChange={(e) => setMic(e.target.value)}>
          {[...new Set(["Built-in mic (preferred)", "System default", ...mics, mic])].map((name) => <option key={name}>{name}</option>)}
        </select>
        <div className="onboard-note" role="status">{micNotice || "Checking Windows settings…"}</div>
        <div className="onboard-controls"><button onClick={() => open("ms-settings:privacy-microphone")}>Windows mic privacy ↗</button><button onClick={() => void refreshMic()}>Check again</button></div>
      </>}
      {step === 2 && <>
        <p className="onboard-kicker">FIRST DICTATION</p><h1 ref={heading} tabIndex={-1}>Try a short sentence.</h1>
        <label htmlFor="setup-shortcut">Shortcut</label>
        <select id="setup-shortcut" value={shortcut} disabled={busy || trying} onChange={(e) => selectShortcut(mode, Number(e.target.value))}>{shortcuts.map((item) => <option key={item.id} value={item.id}>{item.name}</option>)}</select>
        <div className="onboard-controls" role="group" aria-label="Shortcut behavior">{(["hold", "toggle"] as const).map((value) => <button key={value} aria-pressed={value === mode} disabled={busy || trying} onClick={() => selectShortcut(value, shortcut)}>{value === "hold" ? "Hold to talk" : "Press to toggle"}</button>)}</div>
        <p>{mode === "hold" ? "Hold" : "Press"} <kbd>{shortcutLabel}</kbd>, say “This is my first Spitit dictation,” then {mode === "hold" ? "release the shortcut" : "press it again"}. Or record without a shortcut:</p>
        <div className="onboard-controls">
          <button type="button" disabled={busy || (trying && practice !== "button")} onClick={() => recordTest(practice !== "button")}>
            {practice === "button" ? "Stop & transcribe" : "Record test"}
          </button>
          <span role="status">{practice === "starting" ? "Opening microphone…" : practice === "processing" ? "Transcribing…" : trying ? "Listening…" : preview ? "Practice complete" : "Ready"}</span>
        </div>
        <label htmlFor="setup-preview">Practice result</label>
        <textarea id="setup-preview" ref={sample} readOnly value={preview} placeholder={trying ? "Waiting for your practice result…" : "Your words will appear here."} />
        <small>This preview goes through Groq, but doesn’t paste into another app, change your clipboard, or save local history.</small>
      </>}
      {message && <p className="onboard-error" role="alert">{message}</p>}
    </section>
    <footer className="onboard-footer">
      {step > 0 ? <button disabled={busy || trying} onClick={() => { setMessage(""); setStep(step - 1); }}>Back</button> : <button disabled={busy} onClick={finish}>Set up later</button>}
      <button className="onboard-primary" disabled={busy || trying || (step === 0 && !hasKey && !key.trim())} onClick={step === 2 ? finish : next}>{busy ? "Working…" : step === 0 ? (key.trim() ? "Verify & continue" : "Continue") : step === 1 ? "Continue" : "Open Spitit"}</button>
    </footer>
  </main>;
}
