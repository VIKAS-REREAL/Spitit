export const QUICK_PRESETS = [
  { id: "en", name: "English · Raw", desc: "Unedited English recognition. Translates detected Hindi or other non-English speech into English." },
  { id: "en_formatted", name: "English · Formatted", desc: "Cleans up fillers, punctuation, paragraphs, brackets, and clear spoken lists." },
  { id: "hinglish", name: "Hinglish", desc: "Hindi in English letters. English stays English without switching the preset." },
] as const;

export const DICTATION_PRESETS = [
  ...QUICK_PRESETS,
  { id: "auto", name: "Auto Detect", desc: "Detects the language without asking for translation." },
  { id: "hi", name: "Hindi (Devanagari)", desc: "Transcribes Hindi audio into native Devanagari script (हिन्दी)." },
  { id: "mixed_hi_en", name: "Mixed Hindi + English", desc: "Hindi in Devanagari, English words in Latin script." },
  { id: "es", name: "Spanish", desc: "Native Spanish speech recognition." },
  { id: "fr", name: "French", desc: "Native French speech recognition." },
  { id: "de", name: "German", desc: "Native German speech recognition." },
];

export const presetName = (id: string) => DICTATION_PRESETS.find((preset) => preset.id === id)?.name ?? id;
