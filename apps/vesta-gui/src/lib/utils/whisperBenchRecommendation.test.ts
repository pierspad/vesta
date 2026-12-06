import { describe, expect, it } from "vitest";
import {
  parseWhisperBenchCsv,
  parseWhisperBenchTelemetryJson,
  recommendWhisperTier,
  type BenchRow,
  type BenchTelemetry,
} from "./whisperBenchRecommendation";

function makeRow(overrides: Partial<BenchRow> = {}): BenchRow {
  return {
    variant: "cpu",
    backend: "cpu",
    vad: false,
    model: "small",
    wall_seconds: 20,
    audio_seconds: 60,
    realtime_factor: 3.0,
    subtitle_count: 15,
    detected_language: "en",
    status: "ok",
    error: null,
    ...overrides,
  };
}

function makeTelemetry(rows: BenchRow[], overrides: Partial<BenchTelemetry> = {}): BenchTelemetry {
  return {
    schema_version: 1,
    generated_at_unix: 1_700_000_000,
    app_version: "1.0.0",
    os: "linux",
    physical_cores: 8,
    default_threads: 4,
    gpu_backend: "vulkan",
    gpu_supported: true,
    model: "small",
    audio_seconds: 60,
    rows,
    ...overrides,
  };
}

describe("parseWhisperBenchTelemetryJson", () => {
  it("parses valid schema v1 telemetry JSON", () => {
    const raw = makeTelemetry([
      makeRow({ variant: "vulkan+vad", backend: "vulkan", vad: true, wall_seconds: 8, realtime_factor: 7.5 }),
    ]);
    const parsed = parseWhisperBenchTelemetryJson(raw);
    expect(parsed).not.toBeNull();
    expect(parsed?.schema_version).toBe(1);
    expect(parsed?.rows).toHaveLength(1);
    expect(parsed?.rows[0].variant).toBe("vulkan+vad");
    expect(parsed?.rows[0].vad).toBe(true);
  });

  it("rejects non-objects, wrong schema_version, missing rows, or malformed rows", () => {
    expect(parseWhisperBenchTelemetryJson(null)).toBeNull();
    expect(parseWhisperBenchTelemetryJson("string")).toBeNull();
    expect(parseWhisperBenchTelemetryJson([])).toBeNull();
    expect(parseWhisperBenchTelemetryJson({ schema_version: 2, rows: [] })).toBeNull();
    expect(parseWhisperBenchTelemetryJson({ schema_version: 1, rows: "bad" })).toBeNull();
    expect(parseWhisperBenchTelemetryJson({ schema_version: 1, rows: [{ backend: "" }] })).toBeNull();
    expect(
      parseWhisperBenchTelemetryJson({
        schema_version: 1,
        rows: [{ backend: "cpu", status: "ok", wall_seconds: -1 }],
      }),
    ).toBeNull();
  });
});

describe("parseWhisperBenchCsv", () => {
  it("parses exported whisper-bench-results.csv including quoted commas and escaped quotes", () => {
    const csv = [
      "\uFEFFvariant,backend,vad,model,wall_seconds,audio_seconds,realtime_factor,subtitle_count,detected_language,status,error",
      '"vulkan+vad","vulkan","true","small","10.0","60.0","6.0","14","ja","ok",""',
      '"cpu","cpu","false","small","30.0","60.0","2.0","14","ja","ok",""',
      '"cuda","cuda","off","small","1.2","60.0","","0","","error","CUDA init failed, code ""42"""',
    ].join("\r\n");

    const parsed = parseWhisperBenchCsv(csv);
    expect(parsed).not.toBeNull();
    expect(parsed?.schema_version).toBe(1);
    expect(parsed?.model).toBe("small");
    expect(parsed?.audio_seconds).toBe(60.0);
    expect(parsed?.rows).toHaveLength(3);
    expect(parsed?.rows[0]).toMatchObject({
      variant: "vulkan+vad",
      backend: "vulkan",
      vad: true,
      model: "small",
      wall_seconds: 10.0,
      audio_seconds: 60.0,
      realtime_factor: 6.0,
      subtitle_count: 14,
      detected_language: "ja",
      status: "ok",
      error: null,
    });
    expect(parsed?.rows[2]).toMatchObject({
      backend: "cuda",
      vad: false,
      status: "error",
      error: 'CUDA init failed, code "42"',
    });
  });

  it("returns null for empty, header-only, invalid header, or malformed CSV", () => {
    expect(parseWhisperBenchCsv("")).toBeNull();
    expect(parseWhisperBenchCsv("   \n  ")).toBeNull();
    expect(
      parseWhisperBenchCsv(
        "variant,backend,vad,model,wall_seconds,audio_seconds,realtime_factor,subtitle_count,detected_language,status,error",
      ),
    ).toBeNull();
    expect(parseWhisperBenchCsv("foo,bar\n1,2")).toBeNull();
    expect(
      parseWhisperBenchCsv(
        'variant,backend,vad,model,wall_seconds,audio_seconds,realtime_factor,subtitle_count,detected_language,status,error\n"cpu","cpu","false","small","not-a-num","60","2","10","en","ok",""',
      ),
    ).toBeNull();
    expect(
      parseWhisperBenchCsv(
        'variant,backend,vad,model,wall_seconds,audio_seconds,realtime_factor,subtitle_count,detected_language,status,error\n"cpu","cpu","false","small","10","60","2","10","en","ok","unclosed',
      ),
    ).toBeNull();
  });
});

describe("recommendWhisperTier", () => {
  it("recommends vulkan when GPU succeeds with RTF >= 1.0 and beats CPU", () => {
    const telemetry = makeTelemetry([
      makeRow({ variant: "cpu", backend: "cpu", wall_seconds: 30, realtime_factor: 2.0 }),
      makeRow({ variant: "vulkan", backend: "vulkan", wall_seconds: 12, realtime_factor: 5.0 }),
      makeRow({ variant: "vulkan+vad", backend: "vulkan", vad: true, wall_seconds: 10, realtime_factor: 6.0 }),
    ]);

    const rec = recommendWhisperTier(telemetry, null);
    expect(rec.tier).toBe("vulkan");
    expect(rec.source).toBe("benchmark");
    expect(rec.bestRow?.variant).toBe("vulkan+vad");
    expect(rec.bestRow?.rtf).toBe(6.0);
    expect(rec.desktopUsesVulkanNote).toBe(false);
    expect(rec.vadRecommended).toBe(true);
  });

  it("sets desktopUsesVulkanNote when a worker GPU backend like cuda/rocm/sycl wins", () => {
    const telemetry = makeTelemetry([
      makeRow({ variant: "cpu", backend: "cpu", wall_seconds: 30, realtime_factor: 2.0 }),
      makeRow({ variant: "cuda", backend: "cuda", wall_seconds: 5, realtime_factor: 12.0 }),
    ]);

    const rec = recommendWhisperTier(telemetry, null);
    expect(rec.tier).toBe("vulkan");
    expect(rec.source).toBe("benchmark");
    expect(rec.bestRow?.backend).toBe("cuda");
    expect(rec.desktopUsesVulkanNote).toBe(true);
  });

  it("recommends cpu when CPU succeeds with RTF >= 1.0 and GPU failed or tied/slower", () => {
    const telemetry = makeTelemetry([
      makeRow({ variant: "vulkan", backend: "vulkan", status: "error", wall_seconds: 1, realtime_factor: null, error: "vk fail" }),
      makeRow({ variant: "cpu", backend: "cpu", wall_seconds: 24, audio_seconds: 60, realtime_factor: null }),
      makeRow({ variant: "cpu+vad", backend: "cpu", vad: true, wall_seconds: 30, audio_seconds: 60, realtime_factor: null }),
    ]);

    const rec = recommendWhisperTier(telemetry, null);
    expect(rec.tier).toBe("cpu");
    expect(rec.source).toBe("benchmark");
    expect(rec.bestRow?.variant).toBe("cpu");
    expect(rec.bestRow?.rtf).toBeCloseTo(2.5);
    expect(rec.vadRecommended).toBe(false);
  });

  it("recommends cloud when fastest local RTF is below 1.0", () => {
    const telemetry = makeTelemetry([
      makeRow({ variant: "cpu", backend: "cpu", wall_seconds: 120, audio_seconds: 60, realtime_factor: 0.5 }),
      makeRow({ variant: "vulkan", backend: "vulkan", wall_seconds: 75, audio_seconds: 60, realtime_factor: 0.8 }),
    ]);

    const rec = recommendWhisperTier(telemetry, null);
    expect(rec.tier).toBe("cloud");
    expect(rec.source).toBe("benchmark");
    expect(rec.allFailed).toBe(false);
    expect(rec.bestRow?.backend).toBe("vulkan");
    expect(rec.bestRow?.rtf).toBe(0.8);
  });

  it("recommends cloud when all benchmark rows failed", () => {
    const telemetry = makeTelemetry([
      makeRow({ variant: "vulkan", backend: "vulkan", status: "error", realtime_factor: null, error: "no device" }),
      makeRow({ variant: "cpu", backend: "cpu", status: "error", realtime_factor: null, error: "oom" }),
    ]);

    const rec = recommendWhisperTier(telemetry, null);
    expect(rec.tier).toBe("cloud");
    expect(rec.source).toBe("benchmark");
    expect(rec.allFailed).toBe(true);
    expect(rec.bestRow).toBeNull();
    expect(rec.rowCount).toBe(2);
  });

  it("falls back to diagnostics when no telemetry exists", () => {
    const vulkanDiag = recommendWhisperTier(null, {
      compute_backend: "vulkan",
      gpu_compiled: true,
      gpu_device: "AMD Radeon RX 7800",
    });
    expect(vulkanDiag.tier).toBe("vulkan");
    expect(vulkanDiag.source).toBe("diagnostics");
    expect(vulkanDiag.diagnosticsDevice).toBe("AMD Radeon RX 7800");

    const gpuDeviceOnly = recommendWhisperTier(null, {
      compute_backend: "none",
      gpu_compiled: false,
      gpu_device: "NVIDIA RTX 4070",
    });
    expect(gpuDeviceOnly.tier).toBe("vulkan");
    expect(gpuDeviceOnly.source).toBe("diagnostics");

    const cpuDiag = recommendWhisperTier(null, {
      compute_backend: "none",
      gpu_compiled: false,
      gpu_device: null,
    });
    expect(cpuDiag.tier).toBe("cpu");
    expect(cpuDiag.source).toBe("diagnostics");
    expect(cpuDiag.diagnosticsBackend).toBe("CPU");
  });
});
