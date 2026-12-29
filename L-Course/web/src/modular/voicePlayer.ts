/**
 * Unified professor & NPC speech player for L-Course.
 *
 * Uses LoreForge's shared native macOS engine (`lore-voice` via `/api/voice/*`)
 * whenever available (high-quality AVSpeechSynthesizer in desktop & live server),
 * and transparently falls back to Web Speech API (`window.speechSynthesis`) in
 * browser-only / dev preview environments.
 */

export interface VoiceProfile {
  rate: number;
  pitch: number;
}

const PROFESSOR_VOICES: Record<string, VoiceProfile> = {
  tower: { rate: 1.05, pitch: 0.96 },
  flux: { rate: 1.02, pitch: 0.98 },
  orbit: { rate: 1.0, pitch: 1.0 },
  gradient: { rate: 1.06, pitch: 1.02 },
  echo: { rate: 1.04, pitch: 1.08 },
};

export function prepareSpeechText(raw: string): string {
  return raw
    .replace(/K_p|Kₚ|\bKp\b/g, "比例增益 K p")
    .replace(/K_d|\bKd\b/g, "微分阻尼 K d")
    .replace(/K_i|Kᵢ|\bKi\b/g, "積分增益 K i")
    .replace(/e\(t\)/g, "誤差 e of t")
    .replace(/g\(q\)/g, "重力前饋 g of q")
    .replace(/u\(t\)/g, "控制力矩 u of t")
    .replace(/q_target/g, "目標角度")
    .replace(/ω_n/g, "自然頻率")
    .replace(/ζ/g, "阻尼比")
    .replace(/d_k|dₖ/g, "維度 d k")
    .replace(/p_t|pₜ/g, "機率 p t")
    .replace(/\(1\s*[−-]\s*p_t\)ᵞ/g, "調製因子")
    .replace(/->|→/g, "，")
    .replace(/[`*_#]/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

export interface SpeakCallbacks {
  onStart?: () => void;
  onEnd?: () => void;
}

class LoreVoiceEngine {
  private backendAvailable: boolean | null = null;
  private probePromise: Promise<boolean> | null = null;
  private eventSource: EventSource | null = null;
  private generation = 0;
  private activeDone: (() => void) | null = null;
  private activeStarted = false;
  private nativeActive = false;
  private speakingListeners = new Set<(speaking: boolean) => void>();

  private notifySpeaking(val: boolean) {
    this.speakingListeners.forEach((fn) => fn(val));
  }

  public onSpeakingChange(fn: (speaking: boolean) => void): () => void {
    this.speakingListeners.add(fn);
    return () => {
      this.speakingListeners.delete(fn);
    };
  }

  public async probeBackend(): Promise<boolean> {
    if (this.backendAvailable !== null) return this.backendAvailable;
    if (this.probePromise) return this.probePromise;
    this.probePromise = fetch("/api/voice")
      .then((r) => (r.ok ? r.json() : null))
      .then((data: { available?: boolean } | null) => {
        const ok = Boolean(data?.available);
        this.backendAvailable = ok;
        if (ok) this.ensureEventStream();
        return ok;
      })
      .catch(() => {
        this.backendAvailable = false;
        return false;
      });
    return this.probePromise;
  }

  private ensureEventStream() {
    if (this.eventSource || typeof EventSource === "undefined") return;
    try {
      const es = new EventSource("/api/voice/events");
      es.addEventListener("speaking", (ev) => {
        try {
          const data = JSON.parse((ev as MessageEvent).data) as { on?: boolean; speaking?: boolean };
          const isOn = Boolean(data.on ?? data.speaking);
          this.notifySpeaking(isOn);
          if (isOn) {
            this.activeStarted = true;
            this.nativeActive = true;
          } else if (this.activeStarted) {
            this.activeStarted = false;
            this.nativeActive = false;
            const done = this.activeDone;
            this.activeDone = null;
            done?.();
          }
        } catch {
          // ignore malformed SSE event
        }
      });
      es.onerror = () => {
        // EventSource auto-reconnects; keep quiet
      };
      this.eventSource = es;
    } catch {
      // ignore
    }
  }

  public stop(): void {
    this.generation += 1;
    this.activeDone = null;
    this.activeStarted = false;
    this.notifySpeaking(false);
    if (this.backendAvailable && this.nativeActive) {
      this.nativeActive = false;
      void fetch("/api/voice/stop", { method: "POST" }).catch(() => {});
    }
    if (typeof window !== "undefined" && "speechSynthesis" in window) {
      try {
        window.speechSynthesis.cancel();
      } catch {
        // ignore
      }
    }
  }

  public async speak(rawText: string, profileId = "tower", callbacks?: SpeakCallbacks): Promise<void> {
    const clean = prepareSpeechText(rawText);
    if (!clean) return;
    const myGen = ++this.generation;
    this.activeDone = null;
    this.activeStarted = false;

    const profile = PROFESSOR_VOICES[profileId] ?? { rate: 1.02, pitch: 1.0 };
    const useNative = await this.probeBackend();
    if (myGen !== this.generation) return;

    if (useNative) {
      try {
        if (this.nativeActive) {
          this.nativeActive = false;
          await fetch("/api/voice/stop", { method: "POST" });
          if (myGen !== this.generation) return;
        }
        this.activeDone = () => {
          if (myGen === this.generation) callbacks?.onEnd?.();
        };
        const res = await fetch("/api/voice/speak", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            text: clean,
            rate: profile.rate,
            pitch: profile.pitch,
          }),
        });
        if (res.ok && myGen === this.generation) {
          this.nativeActive = true;
          this.notifySpeaking(true);
          callbacks?.onStart?.();
          return;
        }
      } catch {
        // fall through to browser speechSynthesis
      }
    }

    // Browser Web Speech API fallback (works in Chrome / WKWebView even without helper)
    if (typeof window === "undefined" || !("speechSynthesis" in window)) return;
    try {
      window.speechSynthesis.cancel();
      const utter = new SpeechSynthesisUtterance(clean);
      utter.lang = "zh-TW";
      utter.rate = profile.rate;
      utter.pitch = profile.pitch;
      const voices = window.speechSynthesis.getVoices();
      const preferred =
        voices.find((v) => v.lang.toLowerCase() === "zh-tw" && /meijia|siri|enhanced|premium/i.test(v.name)) ??
        voices.find((v) => v.lang.toLowerCase() === "zh-tw") ??
        voices.find((v) => v.lang.toLowerCase().startsWith("zh"));
      if (preferred) utter.voice = preferred;
      utter.onstart = () => {
        if (myGen !== this.generation) return;
        this.notifySpeaking(true);
        callbacks?.onStart?.();
      };
      utter.onend = () => {
        if (myGen !== this.generation) return;
        this.notifySpeaking(false);
        callbacks?.onEnd?.();
      };
      utter.onerror = () => {
        if (myGen !== this.generation) return;
        this.notifySpeaking(false);
      };
      window.speechSynthesis.speak(utter);
    } catch {
      this.notifySpeaking(false);
    }
  }
}

export const loreVoice = new LoreVoiceEngine();
