export interface BenchRow {
  variant: string;
  backend: string;
  vad: boolean;
  model: string;
  wall_seconds: number;
  audio_seconds?: number | null;
  realtime_factor?: number | null;
  subtitle_count?: number;
  detected_language?: string | null;
  status: string;
  error?: string | null;
}

export interface BenchTelemetryHardware {
  nvidia?: boolean;
  amd?: boolean;
  intel_gpu?: boolean;
  vulkan_loader?: boolean;
}

export interface BenchTelemetry {
  schema_version: 1;
  generated_at_unix?: number;
  app_version?: string;
  os?: string;
  physical_cores?: number;
  default_threads?: number;
  gpu_backend?: string;
  gpu_supported?: boolean;
  hardware?: BenchTelemetryHardware;
  model?: string;
  audio_seconds?: number | null;
  rows: BenchRow[];
}

export type WhisperRecommendedTier = "vulkan" | "cpu" | "cloud";
export type WhisperRecommendationSource = "benchmark" | "diagnostics";

export interface WhisperRecommendationCandidate {
  variant: string;
  backend: string;
  vad: boolean;
  model: string;
  wallSeconds: number;
  audioSeconds: number | null;
  rtf: number;
}

export interface WhisperTierRecommendation {
  tier: WhisperRecommendedTier;
  source: WhisperRecommendationSource;
  bestRow: WhisperRecommendationCandidate | null;
  bestCpuRow: WhisperRecommendationCandidate | null;
  bestGpuRow: WhisperRecommendationCandidate | null;
  desktopUsesVulkanNote: boolean;
  vadRecommended: boolean;
  allFailed: boolean;
  rowCount: number;
  okRowCount: number;
  diagnosticsBackend: string | null;
  diagnosticsDevice: string | null;
}

export interface SystemDiagnosticsLike {
  os?: string;
  arch?: string;
  compute_backend?: string;
  gpu_compiled?: boolean;
  gpu_device?: string | null;
}

const EXPECTED_CSV_COLUMNS = [
  "variant",
  "backend",
  "vad",
  "model",
  "wall_seconds",
  "audio_seconds",
  "realtime_factor",
  "subtitle_count",
  "detected_language",
  "status",
  "error",
] as const;

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function asOptionalFiniteNumber(value: unknown): number | null | undefined {
  if (value === undefined || value === null) return value;
  if (typeof value === "number" && Number.isFinite(value) && value >= 0) return value;
  return undefined;
}

function normalizeJsonRow(rawRow: unknown, fallbackModel: string): BenchRow | null {
  if (!isPlainObject(rawRow)) return null;
  if (typeof rawRow.backend !== "string" || !rawRow.backend.trim()) return null;
  if (typeof rawRow.status !== "string" || !rawRow.status.trim()) return null;

  const backend = rawRow.backend.trim();
  const status = rawRow.status.trim();
  const variant =
    typeof rawRow.variant === "string" && rawRow.variant.trim() ? rawRow.variant.trim() : backend;

  let wallSeconds = 0;
  if (rawRow.wall_seconds !== undefined) {
    if (
      typeof rawRow.wall_seconds !== "number" ||
      !Number.isFinite(rawRow.wall_seconds) ||
      rawRow.wall_seconds < 0
    ) {
      return null;
    }
    wallSeconds = rawRow.wall_seconds;
  }

  const audioSeconds = asOptionalFiniteNumber(rawRow.audio_seconds);
  if (rawRow.audio_seconds !== undefined && rawRow.audio_seconds !== null && audioSeconds === undefined) {
    return null;
  }

  const realtimeFactor = asOptionalFiniteNumber(rawRow.realtime_factor);
  if (
    rawRow.realtime_factor !== undefined &&
    rawRow.realtime_factor !== null &&
    realtimeFactor === undefined
  ) {
    return null;
  }

  const vad =
    typeof rawRow.vad === "boolean" ? rawRow.vad : variant.toLowerCase().endsWith("+vad");
  const model = typeof rawRow.model === "string" ? rawRow.model : fallbackModel;
  const subtitleCount =
    typeof rawRow.subtitle_count === "number" && Number.isFinite(rawRow.subtitle_count)
      ? rawRow.subtitle_count
      : undefined;
  const detectedLanguage =
    typeof rawRow.detected_language === "string" ? rawRow.detected_language : null;
  const error = typeof rawRow.error === "string" ? rawRow.error : null;

  return {
    variant,
    backend,
    vad,
    model,
    wall_seconds: wallSeconds,
    audio_seconds: audioSeconds ?? null,
    realtime_factor: realtimeFactor ?? null,
    ...(subtitleCount !== undefined ? { subtitle_count: subtitleCount } : {}),
    detected_language: detectedLanguage,
    status,
    error,
  };
}

/** Validate and normalize a parsed JSON payload matching `whisper-bench-telemetry.json` schema v1. */
export function parseWhisperBenchTelemetryJson(raw: unknown): BenchTelemetry | null {
  if (!isPlainObject(raw)) return null;
  if (raw.schema_version !== 1 || !Array.isArray(raw.rows)) return null;

  const fallbackModel = typeof raw.model === "string" ? raw.model : "";
  const rows: BenchRow[] = [];
  for (const rawRow of raw.rows) {
    const normalized = normalizeJsonRow(rawRow, fallbackModel);
    if (!normalized) return null;
    rows.push(normalized);
  }

  const telemetry: BenchTelemetry = {
    schema_version: 1,
    rows,
  };

  if (typeof raw.generated_at_unix === "number" && Number.isFinite(raw.generated_at_unix)) {
    telemetry.generated_at_unix = raw.generated_at_unix;
  }
  if (typeof raw.app_version === "string") telemetry.app_version = raw.app_version;
  if (typeof raw.os === "string") telemetry.os = raw.os;
  if (typeof raw.physical_cores === "number" && Number.isFinite(raw.physical_cores)) {
    telemetry.physical_cores = raw.physical_cores;
  }
  if (typeof raw.default_threads === "number" && Number.isFinite(raw.default_threads)) {
    telemetry.default_threads = raw.default_threads;
  }
  if (typeof raw.gpu_backend === "string") telemetry.gpu_backend = raw.gpu_backend;
  if (typeof raw.gpu_supported === "boolean") telemetry.gpu_supported = raw.gpu_supported;
  if (isPlainObject(raw.hardware)) {
    telemetry.hardware = {
      nvidia: typeof raw.hardware.nvidia === "boolean" ? raw.hardware.nvidia : undefined,
      amd: typeof raw.hardware.amd === "boolean" ? raw.hardware.amd : undefined,
      intel_gpu: typeof raw.hardware.intel_gpu === "boolean" ? raw.hardware.intel_gpu : undefined,
      vulkan_loader:
        typeof raw.hardware.vulkan_loader === "boolean" ? raw.hardware.vulkan_loader : undefined,
    };
  }
  if (typeof raw.model === "string") telemetry.model = raw.model;
  if (typeof raw.audio_seconds === "number" && Number.isFinite(raw.audio_seconds)) {
    telemetry.audio_seconds = raw.audio_seconds;
  } else if (raw.audio_seconds === null) {
    telemetry.audio_seconds = null;
  }

  return telemetry;
}

function parseCsvRecords(input: string): string[][] | null {
  const rows: string[][] = [];
  let currentRow: string[] = [];
  let currentField = "";
  let inQuotes = false;
  let fieldStarted = false;

  for (let i = 0; i < input.length; i++) {
    const ch = input[i];

    if (inQuotes) {
      if (ch === '"') {
        if (input[i + 1] === '"') {
          currentField += '"';
          i++;
        } else {
          inQuotes = false;
        }
      } else {
        currentField += ch;
      }
      continue;
    }

    if (ch === '"' && !fieldStarted && currentField.length === 0) {
      inQuotes = true;
      fieldStarted = true;
      continue;
    }

    if (ch === ",") {
      currentRow.push(currentField);
      currentField = "";
      fieldStarted = false;
      continue;
    }

    if (ch === "\r" || ch === "\n") {
      if (ch === "\r" && input[i + 1] === "\n") {
        i++;
      }
      currentRow.push(currentField);
      if (currentRow.some((cell) => cell.trim().length > 0)) {
        rows.push(currentRow);
      }
      currentRow = [];
      currentField = "";
      fieldStarted = false;
      continue;
    }

    currentField += ch;
    fieldStarted = true;
  }

  if (inQuotes) return null;

  currentRow.push(currentField);
  if (currentRow.some((cell) => cell.trim().length > 0)) {
    rows.push(currentRow);
  }

  return rows;
}

function parseOptionalCsvNumber(raw: string): { valid: boolean; value: number | null } {
  const trimmed = raw.trim();
  if (!trimmed) return { valid: true, value: null };
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed) || parsed < 0) return { valid: false, value: null };
  return { valid: true, value: parsed };
}

function parseCsvVad(raw: string): boolean | null {
  const normalized = raw.trim().toLowerCase();
  if (normalized === "true" || normalized === "on" || normalized === "1") return true;
  if (normalized === "false" || normalized === "off" || normalized === "0" || normalized === "") {
    return false;
  }
  return null;
}

/** Parse an exported `whisper-bench-results.csv` string into normalized `BenchTelemetry`. */
export function parseWhisperBenchCsv(csvText: string): BenchTelemetry | null {
  if (typeof csvText !== "string") return null;
  const cleaned = csvText.replace(/^\uFEFF/, "").trim();
  if (!cleaned) return null;

  const records = parseCsvRecords(cleaned);
  if (!records || records.length < 2) return null;

  const headers = records[0].map((col) => col.trim().toLowerCase());
  const colIndex = new Map<string, number>();
  headers.forEach((name, idx) => {
    if (name && !colIndex.has(name)) colIndex.set(name, idx);
  });

  for (const requiredCol of EXPECTED_CSV_COLUMNS) {
    if (!colIndex.has(requiredCol)) return null;
  }

  const getCell = (record: string[], col: (typeof EXPECTED_CSV_COLUMNS)[number]): string => {
    const idx = colIndex.get(col)!;
    return record[idx] ?? "";
  };

  const rows: BenchRow[] = [];
  for (let i = 1; i < records.length; i++) {
    const record = records[i];
    if (record.length < headers.length) return null;

    const backend = getCell(record, "backend").trim();
    const status = getCell(record, "status").trim();
    if (!backend || !status) return null;

    const variant = getCell(record, "variant").trim() || backend;
    const vad = parseCsvVad(getCell(record, "vad"));
    if (vad === null) return null;

    const model = getCell(record, "model").trim();

    const wallRaw = getCell(record, "wall_seconds").trim();
    const wallParsed = parseOptionalCsvNumber(wallRaw);
    if (!wallParsed.valid || (wallParsed.value === null && status.toLowerCase() === "ok")) {
      return null;
    }

    const audioParsed = parseOptionalCsvNumber(getCell(record, "audio_seconds"));
    const rtfParsed = parseOptionalCsvNumber(getCell(record, "realtime_factor"));
    const subtitleParsed = parseOptionalCsvNumber(getCell(record, "subtitle_count"));
    if (!audioParsed.valid || !rtfParsed.valid || !subtitleParsed.valid) return null;

    const detectedLang = getCell(record, "detected_language").trim();
    const error = getCell(record, "error").trim();

    rows.push({
      variant,
      backend,
      vad,
      model,
      wall_seconds: wallParsed.value ?? 0,
      audio_seconds: audioParsed.value,
      realtime_factor: rtfParsed.value,
      subtitle_count: subtitleParsed.value ?? 0,
      detected_language: detectedLang || null,
      status,
      error: error || null,
    });
  }

  if (rows.length === 0) return null;

  const firstModel = rows.find((r) => r.model)?.model;
  const firstAudio = rows.find((r) => r.audio_seconds !== null && r.audio_seconds !== undefined)?.audio_seconds ?? null;

  return {
    schema_version: 1,
    ...(firstModel ? { model: firstModel } : {}),
    audio_seconds: firstAudio,
    rows,
  };
}

function isCpuBackend(backend: string): boolean {
  return backend.trim().toLowerCase() === "cpu";
}

function isGpuBackend(backend: string): boolean {
  const normalized = backend.trim().toLowerCase();
  return normalized.length > 0 && normalized !== "cpu" && normalized !== "none";
}

function resolveRtf(row: BenchRow): number | null {
  if (row.status.trim().toLowerCase() !== "ok") return null;
  if (
    typeof row.realtime_factor === "number" &&
    Number.isFinite(row.realtime_factor) &&
    row.realtime_factor >= 0
  ) {
    return row.realtime_factor;
  }
  if (
    typeof row.audio_seconds === "number" &&
    Number.isFinite(row.audio_seconds) &&
    row.audio_seconds >= 0 &&
    typeof row.wall_seconds === "number" &&
    Number.isFinite(row.wall_seconds) &&
    row.wall_seconds > 0
  ) {
    return row.audio_seconds / row.wall_seconds;
  }
  return null;
}

function isBetterCandidate(
  candidate: WhisperRecommendationCandidate,
  currentBest: WhisperRecommendationCandidate | null,
): boolean {
  if (!currentBest) return true;
  if (candidate.rtf !== currentBest.rtf) return candidate.rtf > currentBest.rtf;
  return candidate.wallSeconds < currentBest.wallSeconds;
}

function pickBestCandidate(
  candidates: WhisperRecommendationCandidate[],
): WhisperRecommendationCandidate | null {
  let best: WhisperRecommendationCandidate | null = null;
  for (const candidate of candidates) {
    if (isBetterCandidate(candidate, best)) {
      best = candidate;
    }
  }
  return best;
}

function computeVadRecommended(
  candidates: WhisperRecommendationCandidate[],
  winningRow: WhisperRecommendationCandidate | null,
): boolean {
  const groups = new Map<
    string,
    { vad: WhisperRecommendationCandidate[]; nonVad: WhisperRecommendationCandidate[] }
  >();

  for (const candidate of candidates) {
    const key = `${candidate.backend.trim().toLowerCase()}::${candidate.model.trim().toLowerCase()}`;
    let group = groups.get(key);
    if (!group) {
      group = { vad: [], nonVad: [] };
      groups.set(key, group);
    }
    if (candidate.vad) {
      group.vad.push(candidate);
    } else {
      group.nonVad.push(candidate);
    }
  }

  if (winningRow) {
    const winKey = `${winningRow.backend.trim().toLowerCase()}::${winningRow.model.trim().toLowerCase()}`;
    const winGroup = groups.get(winKey);
    if (winGroup && winGroup.vad.length > 0 && winGroup.nonVad.length > 0) {
      const bestVad = pickBestCandidate(winGroup.vad)!;
      const bestNonVad = pickBestCandidate(winGroup.nonVad)!;
      return isBetterCandidate(bestVad, bestNonVad);
    }
  }

  for (const group of groups.values()) {
    if (group.vad.length === 0 || group.nonVad.length === 0) continue;
    const bestVad = pickBestCandidate(group.vad)!;
    const bestNonVad = pickBestCandidate(group.nonVad)!;
    if (isBetterCandidate(bestVad, bestNonVad)) return true;
  }

  return false;
}

/**
 * Recommend the Whisper execution tier (`"vulkan"`, `"cpu"`, or `"cloud"`)
 * using `whisper-bench` telemetry when available, or falling back to hardware diagnostics.
 */
export function recommendWhisperTier(
  telemetry: BenchTelemetry | null | undefined,
  diagnostics?: SystemDiagnosticsLike | null,
): WhisperTierRecommendation {
  if (telemetry && telemetry.rows.length > 0) {
    const okCandidates: WhisperRecommendationCandidate[] = [];
    for (const row of telemetry.rows) {
      const rtf = resolveRtf(row);
      if (rtf === null) continue;
      okCandidates.push({
        variant: row.variant,
        backend: row.backend,
        vad: row.vad,
        model: row.model,
        wallSeconds: row.wall_seconds,
        audioSeconds: row.audio_seconds ?? null,
        rtf,
      });
    }

    if (okCandidates.length === 0) {
      return {
        tier: "cloud",
        source: "benchmark",
        bestRow: null,
        bestCpuRow: null,
        bestGpuRow: null,
        desktopUsesVulkanNote: false,
        vadRecommended: false,
        allFailed: true,
        rowCount: telemetry.rows.length,
        okRowCount: 0,
        diagnosticsBackend: null,
        diagnosticsDevice: null,
      };
    }

    const bestGpuRow = pickBestCandidate(okCandidates.filter((c) => isGpuBackend(c.backend)));
    const bestCpuRow = pickBestCandidate(okCandidates.filter((c) => isCpuBackend(c.backend)));
    const bestOverallRow = pickBestCandidate(okCandidates);

    let tier: WhisperRecommendedTier;
    let bestRow: WhisperRecommendationCandidate | null;

    if (bestGpuRow && bestGpuRow.rtf >= 1.0 && (!bestCpuRow || bestGpuRow.rtf > bestCpuRow.rtf)) {
      tier = "vulkan";
      bestRow = bestGpuRow;
    } else if (bestCpuRow && bestCpuRow.rtf >= 1.0) {
      tier = "cpu";
      bestRow = bestCpuRow;
    } else {
      tier = "cloud";
      bestRow = bestOverallRow;
    }

    const desktopUsesVulkanNote =
      tier === "vulkan" &&
      bestGpuRow !== null &&
      bestGpuRow.backend.trim().toLowerCase() !== "vulkan";

    return {
      tier,
      source: "benchmark",
      bestRow,
      bestCpuRow,
      bestGpuRow,
      desktopUsesVulkanNote,
      vadRecommended: computeVadRecommended(okCandidates, bestRow),
      allFailed: false,
      rowCount: telemetry.rows.length,
      okRowCount: okCandidates.length,
      diagnosticsBackend: null,
      diagnosticsDevice: null,
    };
  }

  const computeBackend = diagnostics?.compute_backend?.trim().toLowerCase() ?? "";
  const gpuDevice = diagnostics?.gpu_device?.trim() || null;
  const vulkanReady = Boolean(
    (diagnostics?.gpu_compiled && computeBackend === "vulkan") || gpuDevice,
  );
  const diagnosticsBackend = diagnostics
    ? vulkanReady
      ? computeBackend && computeBackend !== "none"
        ? computeBackend.toUpperCase()
        : "GPU"
      : "CPU"
    : null;

  return {
    tier: vulkanReady ? "vulkan" : "cpu",
    source: "diagnostics",
    bestRow: null,
    bestCpuRow: null,
    bestGpuRow: null,
    desktopUsesVulkanNote: false,
    vadRecommended: false,
    allFailed: false,
    rowCount: 0,
    okRowCount: 0,
    diagnosticsBackend,
    diagnosticsDevice: gpuDevice,
  };
}
