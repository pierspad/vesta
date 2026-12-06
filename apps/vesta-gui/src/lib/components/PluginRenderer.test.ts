import { describe, expect, it } from "vitest";
import type { WidgetNode } from "$lib/services/pluginClient";
import {
  applyPatchToTree,
  isSafeExternalUrl,
  normalizePagination,
} from "./PluginRenderer.svelte";

describe("isSafeExternalUrl", () => {
  it("allows http and https URLs", () => {
    expect(isSafeExternalUrl("https://example.com/docs?q=1")).toBe(true);
    expect(isSafeExternalUrl("http://localhost:8080/api")).toBe(true);
    expect(isSafeExternalUrl("  https://sub.example.org/path  ")).toBe(true);
  });

  it("rejects unsafe, relative, and malformed URLs", () => {
    for (const candidate of [
      "javascript:alert(1)",
      "data:text/html,<script>alert(1)</script>",
      "file:///etc/passwd",
      "ftp://example.com/file",
      "vbscript:msgbox(1)",
      "/relative/path",
      "not a url",
      "",
      "   ",
      null,
      undefined,
    ]) {
      expect(isSafeExternalUrl(candidate)).toBe(false);
    }
  });
});

describe("applyPatchToTree", () => {
  const baseTree: WidgetNode = {
    type: "column",
    id: "root",
    children: [
      {
        type: "column",
        id: "left",
        children: [
          { type: "text", id: "a", text: "A" },
          { type: "text", id: "b", text: "B" },
          { type: "text", id: "c", text: "C" },
        ],
      },
      {
        type: "column",
        id: "right",
        children: [{ type: "text", id: "d", text: "D" }],
      },
    ],
  };

  function childIds(tree: WidgetNode, parentId: string): string[] {
    if (tree.id === parentId && "children" in tree && Array.isArray(tree.children)) {
      return tree.children.map((c) => c.id ?? "");
    }
    if ("children" in tree && Array.isArray(tree.children)) {
      for (const child of tree.children) {
        const found = childIds(child, parentId);
        if (found.length) return found;
      }
    }
    return [];
  }

  it("clamps insert index bounds safely and clones the inserted node", () => {
    const newNode: WidgetNode = { type: "text", id: "x", text: "X" };

    const atStart = applyPatchToTree(baseTree, {
      insert: { parentId: "left", index: -5, node: newNode },
    });
    expect(childIds(atStart, "left")).toEqual(["x", "a", "b", "c"]);

    const atEnd = applyPatchToTree(baseTree, {
      insert: { parentId: "left", index: 999, node: newNode },
    });
    expect(childIds(atEnd, "left")).toEqual(["a", "b", "c", "x"]);

    const onNaN = applyPatchToTree(baseTree, {
      insert: { parentId: "left", index: Number.NaN, node: newNode },
    });
    expect(childIds(onNaN, "left")).toEqual(["a", "b", "c", "x"]);

    // Original tree and patch node remain unmutated
    expect(childIds(baseTree, "left")).toEqual(["a", "b", "c"]);
    const withSetProps = applyPatchToTree(baseTree, {
      insert: { parentId: "left", index: 1, node: newNode },
      setProps: { x: { text: "Mutated" } },
    });
    expect((withSetProps as any).children[0].children[1].text).toBe("Mutated");
    expect((newNode as any).text).toBe("X");
  });

  it("moves nodes within the same parent without index offset or double-removal bugs", () => {
    const moveForwardEnd = applyPatchToTree(baseTree, {
      move: { id: "a", newParentId: "left", newIndex: 2 },
    });
    expect(childIds(moveForwardEnd, "left")).toEqual(["b", "c", "a"]);

    const moveForwardMid = applyPatchToTree(baseTree, {
      move: { id: "a", newParentId: "left", newIndex: 1 },
    });
    expect(childIds(moveForwardMid, "left")).toEqual(["b", "a", "c"]);

    const moveBackward = applyPatchToTree(baseTree, {
      move: { id: "c", newParentId: "left", newIndex: 0 },
    });
    expect(childIds(moveBackward, "left")).toEqual(["c", "a", "b"]);

    const moveClampedLow = applyPatchToTree(baseTree, {
      move: { id: "c", newParentId: "left", newIndex: -10 },
    });
    expect(childIds(moveClampedLow, "left")).toEqual(["c", "a", "b"]);

    const moveClampedHigh = applyPatchToTree(baseTree, {
      move: { id: "a", newParentId: "left", newIndex: 50 },
    });
    expect(childIds(moveClampedHigh, "left")).toEqual(["b", "c", "a"]);
  });

  it("moves across parents and avoids dropping nodes on invalid targets or self-moves", () => {
    const crossParent = applyPatchToTree(baseTree, {
      move: { id: "b", newParentId: "right", newIndex: 0 },
    });
    expect(childIds(crossParent, "left")).toEqual(["a", "c"]);
    expect(childIds(crossParent, "right")).toEqual(["b", "d"]);

    const missingTarget = applyPatchToTree(baseTree, {
      move: { id: "b", newParentId: "nonexistent", newIndex: 0 },
    });
    expect(childIds(missingTarget, "left")).toEqual(["a", "b", "c"]);

    const selfMove = applyPatchToTree(baseTree, {
      move: { id: "left", newParentId: "left", newIndex: 0 },
    });
    expect(childIds(selfMove, "root")).toEqual(["left", "right"]);
  });
});

describe("normalizePagination", () => {
  it("guards non-finite values and clamps page and totalPages bounds", () => {
    expect(normalizePagination(undefined, undefined)).toEqual({ currentPage: 1, totalPages: 1 });
    expect(normalizePagination(Number.NaN, Number.POSITIVE_INFINITY)).toEqual({
      currentPage: 1,
      totalPages: 1,
    });
    expect(normalizePagination(-3, 0)).toEqual({ currentPage: 1, totalPages: 1 });
    expect(normalizePagination(10, 4)).toEqual({ currentPage: 4, totalPages: 4 });
    expect(normalizePagination(2.8, 5.9)).toEqual({ currentPage: 2, totalPages: 5 });
    expect(normalizePagination("bad", "bad")).toEqual({ currentPage: 1, totalPages: 1 });
  });
});
