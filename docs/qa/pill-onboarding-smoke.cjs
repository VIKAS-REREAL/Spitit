// Run from the repo root after npm run build. Requires jsdom 26.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { JSDOM } = require('jsdom');
const asset = fs.readdirSync('dist/assets').find((f) => f.endsWith('.js'));
const bundle = fs.readFileSync(`dist/assets/${asset}`, 'utf8');
const settle = () => new Promise((resolve) => setTimeout(resolve, 85));

function windowFor(label, handlers = {}) {
  const {window: w} = new JSDOM('<div id="root"></div>', {
    url: 'https://tauri.localhost/', runScripts: 'outside-only', pretendToBeVisual: true,
  });
  let sequence = 0;
  const callbacks = new Map();
  const subscriptions = new Map();
  const calls = [];
  w.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label }, currentWebview: { label } },
    transformCallback(handler) { const id = ++sequence; callbacks.set(id, handler); return id; },
    async invoke(command, args) {
      if (command === 'plugin:event|listen') {
        subscriptions.set(args.handler, {name: args.event, handler: callbacks.get(args.handler)});
        return args.handler;
      }
      if (command === 'plugin:event|unlisten') return;
      calls.push([command, args]);
      if (command in handlers) return handlers[command](args);
    },
  };
  w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: (_, id) => subscriptions.delete(id) };
  w.eval(bundle);
  return {
    w, calls,
    emit(name, payload) { for (const s of subscriptions.values()) if (s.name === name) s.handler({event: name, payload}); },
    buttons() { return [...w.document.querySelectorAll('button')].map((b) => b.textContent.trim()); },
    async click(text) {
      const button = [...w.document.querySelectorAll('button')].find((b) => b.textContent.trim() === text);
      assert.ok(button && !button.disabled, `Unavailable button: ${text}`);
      button.click(); await settle();
    },
  };
}

async function verifyPill() {
  let buttons = 0;
  let time = 1000;
  const t = windowFor('pill', { pill_pointer: () => [buttons, true] });
  Object.defineProperty(t.w.performance, 'now', { value: () => time });
  const d = t.w.document;
  const button = (label) => d.querySelector(`[aria-label="${label}"]`);
  try {
    await settle();
    t.emit('recording_state', 'recording'); await settle();
    d.querySelector('.pill-timer').dispatchEvent(new t.w.MouseEvent('mousedown', {bubbles: true, button: 0}));
    assert.equal(t.calls.filter(([c]) => c === 'start_pill_drag').length, 1);
    const cross = button('Cancel recording');
    assert.ok(cross.querySelector('svg'));
    cross.dispatchEvent(new t.w.MouseEvent('mousedown', {bubbles: true, button: 0}));
    cross.click();
    assert.equal(t.calls.filter(([c]) => c === 'start_pill_drag').length, 1);
    assert.ok(t.calls.some(([c]) => c === 'cancel_recording'));

    t.emit('recording_state', 'processing'); await settle();
    assert.match(d.body.textContent, /Transcribing/);
    await new Promise((resolve) => setTimeout(resolve, 3600));
    assert.match(d.body.textContent, /Still working/);
    assert.ok(!t.calls.some(([c]) => c === 'hide_pill_window'));
    t.emit('transcript_meta', {word_count: 3, copied_only: false}); await settle();
    assert.match(d.body.textContent, /3 words/);

    t.emit('recording_state', 'error:ERR_MIC_PRIVACY_GLOBAL: Microphone off'); await settle();
    assert.match(d.body.textContent, /Microphone access is off/);
    assert.ok(t.buttons().includes('Open settings'));
    assert.equal(d.querySelector('select,.pill-preset-toggle'), null);
    buttons = 1; time = 1500; await settle();
    assert.ok(button('Dismiss error'), 'Click during grace must not hide');
    time = 3100; await settle();
    assert.ok(button('Dismiss error'), 'Held click must not hide when grace ends');
    buttons = 0; await settle(); buttons = 1; await settle();
    assert.equal(d.querySelector('.pill-capsule'), null);
    assert.ok(t.calls.some(([c]) => c === 'hide_pill_window'));
    assert.ok(!t.calls.some(([c]) => c === 'discard_failed_dictation'));

    t.emit('recording_state', 'error:retry:0:ERR_FORMAT:raw'); await settle();
    await t.click('Next preset ⌄');
    assert.ok(t.buttons().includes('English · Raw'));
    assert.ok(t.buttons().includes('Hinglish'));
    await t.click('Hinglish');
    assert.ok(t.calls.some(([c,a]) => c === 'set_app_language' && a.language === 'hinglish'));
    button('Dismiss error').click(); await settle();
    assert.equal(d.querySelector('.pill-capsule'), null);
    assert.ok(t.calls.some(([c]) => c === 'discard_failed_dictation'));
  } finally { t.w.close(); }
}

async function verifyOnboarding() {
  const t = windowFor('splash', {
    has_api_key: () => true,
    get_all_settings: () => ({microphone_device: 'System default', mode: 'hold', hotkey_preset: 1}),
    get_hotkey_presets: () => [{id: 1, name: 'Alt + Shift', keys_label: 'Left Alt + Left Shift'}],
    onboarding_mic_access: () => { throw 'ERR_MIC_PRIVACY_GLOBAL: Microphone blocked in Windows'; },
    list_mics: () => [{name: 'Mock Microphone'}],
  });
  const d = t.w.document;
  try {
    await settle();
    assert.match(d.querySelector('h1').textContent, /Speak/);
    await t.click('Continue');
    assert.match(d.body.textContent, /Microphone blocked in Windows/);
    await t.click('Continue');
    assert.ok(t.calls.some(([c,a]) => c === 'save_onboarding_options' && a.microphone === 'System default'));
    await t.click('Press to toggle');
    assert.ok(t.calls.some(([c,a]) => c === 'save_onboarding_options' && a.mode === 'toggle'));
    await t.click('Record test');
    assert.ok(t.calls.some(([c,a]) => c === 'onboarding_recording' && a.record));
    t.emit('onboarding_capture_state', 'recording:button'); await settle();
    await t.click('Stop & transcribe');
    assert.ok(t.calls.some(([c,a]) => c === 'onboarding_recording' && !a.record));
    t.emit('onboarding_capture_state', 'processing'); await settle();
    assert.match(d.body.textContent, /Transcribing/);
    t.emit('onboarding_transcript', 'First dictation preview'); await settle();
    assert.equal(d.querySelector('textarea').value, 'First dictation preview');
    await t.click('Open Spitit');
    assert.ok(t.calls.some(([c]) => c === 'finish_onboarding'));
  } finally { t.w.close(); }
}

verifyPill().then(verifyOnboarding).then(() => console.log('Pill and onboarding DOM smoke passed')).catch((err) => { console.error(err); process.exitCode = 1; });
