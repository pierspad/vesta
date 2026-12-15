import { invokeCommand as invoke } from "$lib/services/tauriClient";
import * as vestaConfig from "$lib/config/vestaConfig";

class AnkiStore {
  url = $state("http://127.0.0.1:8765");
  status = $state<"unknown" | "checking" | "online" | "offline">("unknown");
  version = $state<number | null>(null);
  decks = $state<string[]>([]);
  dictionaryLookup = $state(true);
  autoCardFont = $state<boolean>(true);
  embedCardFont = $state<boolean>(true);

  constructor() {
    this.initFromConfig();
  }

  private initFromConfig() {
    this.url = vestaConfig.getItem("vesta-ankiconnect-url") || "http://127.0.0.1:8765";
    this.dictionaryLookup = vestaConfig.getItem("vesta-dictionary-lookup-enabled") !== "false";
    const savedAutoFont = vestaConfig.getItem("vesta-auto-card-font");
    this.autoCardFont = savedAutoFont !== "false";
    const savedEmbedFont = vestaConfig.getItem("vesta-embed-card-font");
    this.embedCardFont = savedEmbedFont !== "false";
  }

  reinit() {
    this.initFromConfig();
    void this.checkConnection(true);
  }

  setUrl(newUrl: string) {
    this.url = newUrl;
    try {
      vestaConfig.setItem("vesta-ankiconnect-url", newUrl);
    } catch {}
  }

  setDictionaryLookup(val: boolean) {
    this.dictionaryLookup = val;
    vestaConfig.setItem("vesta-dictionary-lookup-enabled", String(val));
  }

  setAutoCardFont(val: boolean) {
    this.autoCardFont = val;
    try {
      vestaConfig.setItem("vesta-auto-card-font", String(val));
    } catch {}
  }

  setEmbedCardFont(val: boolean) {
    this.embedCardFont = val;
    try {
      vestaConfig.setItem("vesta-embed-card-font", String(val));
    } catch {}
  }

  async sentenceHashes(expression: string): Promise<string[]> {
    try {
      return await invoke<string[]>("ankiconnect_sentence_hashes", { url: this.url, expression });
    } catch (error) {
      // A broken connection must never silently turn a filtered export into a full export.
      void this.checkConnection(true);
      throw error;
    }
  }

  async checkConnection(silent = false): Promise<boolean> {
    if (!silent || this.status === "unknown") {
      this.status = "checking";
    }
    try {
      this.version = await invoke<number>("ankiconnect_ping", { url: this.url });
      this.status = "online";
      try {
        this.decks = await invoke<string[]>("ankiconnect_deck_names", { url: this.url });
      } catch {
        // Ping succeeded; keep status online even if deck list fetch failed
      }
      return true;
    } catch (err) {
      this.status = "offline";
      this.version = null;
      this.decks = [];
      return false;
    }
  }
}

export const ankiStore = new AnkiStore();
