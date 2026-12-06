import type {
  ButtonWidget,
  LanguageSelectWidget,
  PluginFooter,
  PluginPatch,
  RowWidget,
  WidgetNode,
} from "$lib/services/pluginClient";
import { extendedLanguages, languages } from "$lib/config/languages";

/** Checks whether a URL uses an allowed http or https scheme. */
export function isSafeExternalUrl(url: string | undefined | null): boolean {
  if (typeof url !== "string") return false;
  const trimmed = url.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === "http:" || parsed.protocol === "https:";
  } catch {
    return false;
  }
}

/** Clamps and normalizes pagination page and totalPages values. */
export function normalizePagination(
  page: unknown,
  totalPages: unknown
): { currentPage: number; totalPages: number } {
  const rawTotal = Number(totalPages);
  const safeTotal = Number.isFinite(rawTotal) ? Math.max(1, Math.floor(rawTotal)) : 1;
  const rawPage = Number(page);
  const safePage = Number.isFinite(rawPage)
    ? Math.min(safeTotal, Math.max(1, Math.floor(rawPage)))
    : 1;
  return { currentPage: safePage, totalPages: safeTotal };
}

function clampPatchIndex(index: number | undefined, length: number): number {
  if (index === undefined || !Number.isFinite(index)) return length;
  return Math.min(length, Math.max(0, Math.trunc(index)));
}

function containsNodeId(node: any, targetId: string): boolean {
  if (!node) return false;
  if (node.id === targetId) return true;
  if (Array.isArray(node.children)) {
    return node.children.some((child: any) => containsNodeId(child, targetId));
  }
  return false;
}

function findParentOf(node: any, targetId: string): { parent: any; index: number } | null {
  if (!node || !Array.isArray(node.children)) return null;
  const index = node.children.findIndex((c: any) => c?.id === targetId);
  if (index !== -1) return { parent: node, index };
  for (const child of node.children) {
    const match = findParentOf(child, targetId);
    if (match) return match;
  }
  return null;
}

function findNodeById(node: any, targetId: string): any | null {
  if (!node) return null;
  if (node.id === targetId) return node;
  if (Array.isArray(node.children)) {
    for (const child of node.children) {
      const match = findNodeById(child, targetId);
      if (match) return match;
    }
  }
  return null;
}

/** Applies a declarative plugin patch (move, visibility, setProps, insert, remove) immutably to a widget tree. */
export function applyPatchToTree(root: WidgetNode, patch: PluginPatch): WidgetNode {
  const current = JSON.parse(JSON.stringify(root));

  if (patch.move) {
    const source = findParentOf(current, patch.move.id);
    const targetParent = findNodeById(current, patch.move.newParentId);
    if (source && targetParent && Array.isArray(targetParent.children)) {
      const candidate = source.parent.children[source.index];
      if (!containsNodeId(candidate, patch.move.newParentId)) {
        const [movedNode] = source.parent.children.splice(source.index, 1);
        const insertIdx = clampPatchIndex(patch.move.newIndex, targetParent.children.length);
        targetParent.children.splice(insertIdx, 0, movedNode);
      }
    }
  }

  let inserted = false;
  function visit(node: any) {
    if (!node) return;
    const id = node.id;
    if (id) {
      if (patch.visibility && patch.visibility[id] !== undefined) {
        node.hidden = !patch.visibility[id];
      }
      if (patch.setProps && patch.setProps[id]) {
        Object.assign(node, patch.setProps[id]);
      }
      if (!inserted && patch.insert && patch.insert.parentId === id && Array.isArray(node.children)) {
        inserted = true;
        const idx = clampPatchIndex(patch.insert.index, node.children.length);
        node.children.splice(idx, 0, JSON.parse(JSON.stringify(patch.insert.node)));
      }
    }

    if (Array.isArray(node.children)) {
      if (patch.remove) {
        node.children = node.children.filter((c: any) => c.id !== patch.remove!.id);
      }
      for (const child of node.children) {
        visit(child);
      }
    }
  }

  visit(current);
  return current;
}

/** Applies a patch across all slots of a plugin footer. */
export function applyPatchToFooter(footer: PluginFooter, patch: PluginPatch): PluginFooter {
  const patchArray = (nodes?: WidgetNode[]) => nodes?.map((node) => applyPatchToTree(node, patch));
  return {
    left: patchArray(footer.left),
    center: patchArray(footer.center),
    right: patchArray(footer.right),
  };
}

/** Returns true when a plugin footer contains at least one widget node. */
export function hasFooterContent(footer?: PluginFooter | null): boolean {
  if (!footer) return false;
  return !!(footer.left?.length || footer.center?.length || footer.right?.length);
}

/** Flattens all widget nodes across footer slots. */
export function footerNodes(footer: PluginFooter | null): WidgetNode[] {
  if (!footer) return [];
  return [...(footer.left ?? []), ...(footer.center ?? []), ...(footer.right ?? [])];
}

/** Checks whether a media source string refers to a local filesystem path. */
export function isLocalMediaPath(src: string | undefined): boolean {
  if (!src) return false;
  const trimmed = src.trim();
  if (!trimmed || /^(https?:|blob:|data:|stream:)/i.test(trimmed)) return false;
  return trimmed.startsWith("/") || trimmed.startsWith("~") || /^[A-Za-z]:[\\/]/.test(trimmed);
}

/** Collects local media src and poster paths from mediaPlayer widgets in a tree. */
export function collectMediaPlayerPaths(node: WidgetNode | null | undefined, out: string[]): void {
  if (!node) return;
  if (node.type === "mediaPlayer") {
    if (isLocalMediaPath(node.src)) out.push(node.src!.trim());
    if (isLocalMediaPath(node.poster)) out.push(node.poster!.trim());
  }
  if ("children" in node && Array.isArray(node.children)) {
    for (const child of node.children) {
      collectMediaPlayerPaths(child, out);
    }
  }
}

/** Populates default widget and settings field values into the reactive values map. */
export function collectWidgetDefaults(
  node: WidgetNode | null | undefined,
  values: Record<string, any>,
  syncPagination = false
): void {
  if (!node) return;
  if ("id" in node && node.id) {
    const id = node.id;
    if (node.type === "pagination") {
      const { currentPage } = normalizePagination(node.page, node.totalPages);
      if (syncPagination && node.page !== undefined) {
        values[id] = currentPage;
      } else if (values[id] === undefined) {
        values[id] = currentPage;
      }
    } else if (values[id] === undefined) {
      if ("defaultValue" in node && node.defaultValue !== undefined) {
        values[id] = node.defaultValue;
      } else if (node.type === "checkbox") {
        values[id] = false;
      } else if (node.type === "numberInput") {
        values[id] = 0;
      } else if (
        node.type === "textInput" ||
        node.type === "textArea" ||
        node.type === "passwordInput" ||
        node.type === "pathInput"
      ) {
        values[id] = "";
      } else if (node.type === "languageSelect") {
        values[id] = "en";
      } else if (node.type === "segmented") {
        values[id] = (node as any).options?.[0]?.value ?? "";
      }
    }
  }
  if (node.type === "settings") {
    for (const field of node.fields) {
      if (values[field.id] === undefined && field.defaultValue !== undefined) {
        values[field.id] = field.defaultValue;
      }
    }
  }
  if ("children" in node && Array.isArray(node.children)) {
    for (const child of node.children) {
      collectWidgetDefaults(child, values, syncPagination);
    }
  }
}

/** Returns true if a button should be hoisted into the plugin title bar. */
export function inTitleBar(node: WidgetNode): boolean {
  return (
    node.type === "button" &&
    (node.placement === "header" || (!node.placement && node.variant === "settings"))
  );
}

/** Extracts visible buttons destined for the plugin title bar. */
export function headerButtons(node: WidgetNode | null, expertMode: boolean): ButtonWidget[] {
  if (!node || node.hidden || (node.expertOnly && !expertMode)) return [];
  if (node.type === "button" && inTitleBar(node)) return [node];
  return "children" in node && Array.isArray(node.children)
    ? node.children.flatMap((child) => headerButtons(child, expertMode))
    : [];
}

/** Filters visible row children while respecting expert mode and header-hoisted buttons. */
export function visibleRowChildren(
  node: RowWidget,
  expertMode: boolean,
  hasHeader: boolean
): WidgetNode[] {
  return node.children.filter(
    (child) => !child.hidden && (!child.expertOnly || expertMode) && (!hasHeader || !inTitleBar(child))
  );
}

/** Finds a widget node by ID within a single widget tree. */
export function findWidgetInTree(node: WidgetNode | null, id: string): WidgetNode | undefined {
  if (node?.id === id) return node;
  if (node && "children" in node && Array.isArray(node.children)) {
    for (const child of node.children) {
      const match = findWidgetInTree(child, id);
      if (match) return match;
    }
  }
}

/** Finds a widget node by ID across the root tree and footer nodes. */
export function findWidget(
  root: WidgetNode | null,
  footer: PluginFooter | null,
  id: string
): WidgetNode | undefined {
  const match = findWidgetInTree(root, id);
  if (match) return match;
  for (const fNode of footerNodes(footer)) {
    const footerMatch = findWidgetInTree(fNode, id);
    if (footerMatch) return footerMatch;
  }
}

/** Finds a button widget by ID across the root tree and footer nodes. */
export function findButton(
  root: WidgetNode | null,
  footer: PluginFooter | null,
  id: string
): ButtonWidget | undefined {
  const match = findWidget(root, footer, id);
  if (match?.type === "button") return match;
}

/** Checks whether a button is missing any required input value. */
export function isMissingRequiredInput(node: ButtonWidget, values: Record<string, any>): boolean {
  return (
    !!node.requiresAny?.length &&
    !node.requiresAny.some((id) => {
      const value = values[id];
      return typeof value === "string" ? value.trim().length > 0 : value != null && value !== false;
    })
  );
}

/** Checks whether a widget tree contains a droppable file pathInput widget. */
export function hasFileDrop(node: WidgetNode | null): boolean {
  if (!node) return false;
  if (node.type === "pathInput") return node.pickerType === "file" && node.drop === true;
  return "children" in node && Array.isArray(node.children) && node.children.some(hasFileDrop);
}

/** Formats numeric or CSS gap values for flex/grid containers. */
export function formatGap(gap?: number | string): string {
  if (gap === undefined || gap === null) return "0.75rem";
  if (typeof gap === "number") return `${gap * 0.25}rem`;
  return gap;
}

/** Maps row alignment names to Tailwind flex alignment classes. */
export function getRowAlign(align?: string): string {
  if (align === "start") return "items-start justify-start";
  if (align === "center") return "items-center justify-start";
  if (align === "end") return "items-end justify-start";
  if (align === "between") return "items-center justify-between";
  return "items-center";
}

/** Computes Tailwind width class for a row child widget. */
export function getRowChildClass(child: WidgetNode): string {
  return child.width && typeof child.width === "string" && child.width.startsWith("w-")
    ? child.width
    : "";
}

/** Computes inline flex and width styles for a row child widget. */
export function getRowChildStyle(child: WidgetNode): string {
  const flexStyle =
    child.flex !== undefined ? `flex: ${child.flex} ${child.flex} 0px; min-width: 0;` : "";
  const widthStyle =
    child.width && typeof child.width === "number"
      ? `width: ${child.width}px;`
      : child.width && typeof child.width === "string" && !child.width.startsWith("w-")
        ? `width: ${child.width};`
        : "";
  return `${flexStyle}${widthStyle}`;
}

/** Builds SearchableSelect options for a languageSelect widget. */
export function buildLanguageSelectOptions(node: LanguageSelectWidget) {
  const catalog = node.scope === "core" ? languages : extendedLanguages;
  const available = node.codes
    ? [...new Set(node.codes)].flatMap((code) => catalog.filter((language) => language.code === code))
    : catalog;
  return available.map((language) => ({
    value: language.code,
    label:
      node.names === "english"
        ? language.nameEn
        : node.names === "native" || language.nameEn === language.name
          ? language.name
          : `${language.nameEn} (${language.name})`,
    searchTerms: `${language.nameEn} ${language.name} ${language.code}`,
    icon: node.showFlags === false ? undefined : language.flag,
  }));
}

/** Maps text variant names to Tailwind color classes. */
export function getTextVariantClass(variant?: string): string {
  if (variant === "muted") return "text-gray-400";
  if (variant === "danger") return "text-rose-400";
  if (variant === "success") return "text-emerald-400";
  return "text-gray-200";
}

/** Maps text size names to Tailwind font-size classes. */
export function getTextSizeClass(size?: string): string {
  if (size === "sm") return "text-xs";
  if (size === "lg") return "text-lg";
  return "text-sm";
}

export interface ResolvedHintAndLink {
  text: string;
  link?: { label: string; url: string };
}

/** Extracts normalized hint text and safe external link metadata from widget hint/helpText/link fields. */
export function resolveHintAndLink(
  hint?: string | { text?: string; link?: { label: string; url: string } },
  helpText?: string,
  link?: { label: string; url: string }
): ResolvedHintAndLink {
  let rawText = "";
  let extractedLink = link;

  if (typeof hint === "string") {
    rawText = hint;
  } else if (hint && typeof hint === "object") {
    rawText = hint.text ?? "";
    if (!extractedLink && hint.link) {
      extractedLink = hint.link;
    }
  } else if (helpText) {
    rawText = helpText;
  }

  // Check if rawText contains markdown link syntax: [label](url)
  const mdMatch = rawText.match(/\[([^\]]+)\]\((https?:\/\/[^\)]+)\)/);
  if (mdMatch) {
    if (!extractedLink) {
      extractedLink = { label: mdMatch[1], url: mdMatch[2] };
    }
    rawText = rawText.replace(mdMatch[0], "").trim();
  }

  // Deduplicate redundant bracketed label if extracted link matches
  if (extractedLink && extractedLink.label) {
    rawText = rawText.replace(`[${extractedLink.label}]`, "").trim();
  }

  if (extractedLink && !isSafeExternalUrl(extractedLink.url)) {
    extractedLink = undefined;
  }

  return { text: rawText, link: extractedLink };
}

export const cardAccentClasses: Record<string, string> = {
  purple: "text-purple-400",
  indigo: "text-indigo-400",
  cyan: "text-cyan-400",
  emerald: "text-emerald-400",
  amber: "text-amber-400",
  blue: "text-blue-400",
  orange: "text-orange-400",
};

/** Maps image aspect ratios to Tailwind aspect classes. */
export function getImageAspectClass(aspect?: string): string {
  if (aspect === "square") return "aspect-square";
  if (aspect === "poster") return "aspect-[2/3]";
  if (aspect === "wide") return "aspect-video";
  return "";
}

/** Maps list thumbnail layout and aspect ratio to Tailwind sizing classes. */
export function getListThumbSizeClass(imageAspect?: string, layout?: string): string {
  if (layout === "grid") {
    if (imageAspect === "poster") return "w-full aspect-[2/3]";
    if (imageAspect === "wide") return "w-full aspect-video";
    return "w-full aspect-square";
  }
  if (imageAspect === "poster") return "w-12 aspect-[2/3]";
  if (imageAspect === "wide") return "w-20 aspect-video";
  return "w-12 h-12";
}

/** Maps plugin button variant names to CSS action classes. */
export function getButtonVariantClass(variant?: string): string {
  if (variant === "flashcards" || variant === "synchronize") {
    return `plugin-action plugin-workflow-action plugin-workflow-${variant}`;
  }
  if (variant === "settings") return "plugin-settings-button plugin-action";
  if (variant === "accent") return "plugin-action plugin-action-accent";
  if (variant === "secondary") return "btn-secondary btn-compact";
  if (variant === "danger") return "plugin-action plugin-action-danger";
  if (variant === "success") return "plugin-action plugin-action-success";
  return "plugin-action plugin-action-primary";
}
