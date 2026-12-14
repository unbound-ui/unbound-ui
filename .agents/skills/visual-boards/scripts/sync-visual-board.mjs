#!/usr/bin/env node
/**
 * Generic pure-display visual gallery in-place sync script.
 * Supports single-board and hub-and-boards modes, single-platform and
 * dual-platform side-by-side layouts, and bilingual (zh/en) punctuation.
 *
 * Modes:
 * 1. Local media preflight (--check-file <path>, repeatable):
 *    Magic-byte and size checks for WebP (<= 1 MiB, blocks PNG) and
 *    H.264 MP4 (<= 4 MiB, blocks WebM/GIF).
 * 2. Single-item in-place replacement:
 *    --replace-image / --replace-image-pair / --replace-image-win /
 *    --replace-image-linux / --replace-image-left / --replace-image-right /
 *    --replace-video / --replace-video-pair
 * 3. Full scene block update:
 *    --scene <id> --title <text> with --image / --image-pair / --video / --video-pair
 *
 * Hard gates:
 * - Actual writes require --qa-checked (exempted for --dry-run);
 * - Blocks duplicate user-attachments URLs across the board body and
 *   identical left/right URLs in dual-platform pairs;
 * - Enforces pure-display text hygiene (no <details>, Lavapipe/Xvfb/Win2025,
 *   PR #N / Spec #N, or YYYY-MM-DD dates).
 */

import { execFileSync } from "node:child_process";
import { readFileSync, statSync } from "node:fs";
import { resolve } from "node:path";

const ASSET_URL_PATTERN = "https:\\/\\/github\\.com\\/user-attachments\\/assets\\/[0-9a-f-]+";
const IMAGE_SOFT_LIMIT_BYTES = 300 * 1024;
const IMAGE_HARD_LIMIT_BYTES = 1024 * 1024;
const VIDEO_SOFT_LIMIT_BYTES = 1536 * 1024;
const VIDEO_HARD_LIMIT_BYTES = 4 * 1024 * 1024;
const MIN_MEDIA_BYTES = 1024;

const FULLWIDTH_COLON = "\uFF1A";
const FULLWIDTH_LPAREN = "\uFF08";
const FULLWIDTH_RPAREN = "\uFF09";
const HAN_RE = /[\u4E00-\u9FFF]/;

function printUsage() {
  console.log(
    [
      "Usage: node sync-visual-board.mjs [options]",
      "",
      "Options:",
      "  --check-file <path>              Preflight local WebP/MP4 media (repeatable)",
      "  --repo <owner/repo>              Target GitHub repo (auto-inferred if omitted)",
      "  --manifest <path>                Visual manifest path (default: .github/visual-manifest.toml)",
      "  --board <id>                     Board ID from [[visual_boards]] (or 'default' in single-board mode)",
      "  --issue <number>                 Explicit GitHub issue number override",
      "  --platforms <Left,Right>         Dual-platform column labels (default: Windows,Linux)",
      "  --lang <zh|en>                   Output punctuation language (auto-detected if omitted)",
      "  --scene <id>                     Scene block ID for full block upsert",
      "  --title <text>                   Section heading for --scene",
      "  --image <Name|Caption|URL>       Single-platform WebP item",
      "  --image-pair <Name|Caption|L|R>  Dual-platform side-by-side WebP table",
      "  --video <Name|Caption|URL>       Single-platform MP4 bare link item",
      "  --video-pair <Name|Caption|L|R>  Dual-platform stacked MP4 bare links",
      "  --replace-image <Name|Caption|URL>",
      "  --replace-image-pair <Name|Caption|L|R>",
      "  --replace-image-win <Name|Caption|URL>    Alias for --replace-image-left",
      "  --replace-image-linux <Name|Caption|URL>  Alias for --replace-image-right",
      "  --replace-image-left <Name|Caption|URL>",
      "  --replace-image-right <Name|Caption|URL>",
      "  --replace-video <Name|Caption|URL>",
      "  --replace-video-pair <Name|Caption|L|R>",
      "  --dry-run                        Preview changes without editing GitHub issue",
      "  --qa-checked                     Confirm all 6 Capture-as-QA visual gates passed",
      "  -h, --help                       Show this help message",
    ].join("\n"),
  );
}

function parsePlatforms(raw) {
  const parts = raw
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
  if (parts.length !== 2 || parts[0].toLowerCase() === parts[1].toLowerCase()) {
    throw new Error(`Invalid --platforms value (expected two distinct labels 'Left,Right'): ${raw}`);
  }
  for (const label of parts) {
    validatePureDisplayText(label, "--platforms label");
  }
  return parts;
}

function parseArgs(argv) {
  const options = {
    repo: "",
    manifest: ".github/visual-manifest.toml",
    board: "",
    issue: null,
    platforms: ["Windows", "Linux"],
    lang: "",
    scene: "",
    title: "",
    items: [],
    replaceOps: [],
    checkFiles: [],
    dryRun: false,
    qaChecked: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const key = argv[i];
    if (key === "--help" || key === "-h") {
      options.help = true;
      return options;
    }
    if (key === "--dry-run") {
      options.dryRun = true;
      continue;
    }
    if (key === "--qa-checked") {
      options.qaChecked = true;
      continue;
    }
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`Missing value for option ${key}`);
    }
    i += 1;
    switch (key) {
      case "--repo":
        options.repo = value.trim();
        break;
      case "--manifest":
        options.manifest = value;
        break;
      case "--board":
        options.board = value.trim();
        break;
      case "--issue": {
        if (!/^\d+$/.test(value.trim()) || Number(value.trim()) <= 0) {
          throw new Error(`Invalid --issue number: ${value}`);
        }
        options.issue = Number(value.trim());
        break;
      }
      case "--platforms":
        options.platforms = parsePlatforms(value);
        break;
      case "--lang": {
        const normalized = value.trim().toLowerCase();
        if (normalized !== "zh" && normalized !== "en") {
          throw new Error(`Invalid --lang value (expected 'zh' or 'en'): ${value}`);
        }
        options.lang = normalized;
        break;
      }
      case "--scene":
        options.scene = value.trim();
        break;
      case "--title":
        options.title = value.trim();
        break;
      case "--check-file":
        options.checkFiles.push(value);
        break;
      case "--image":
        options.items.push({ type: "image", raw: value });
        break;
      case "--image-pair":
        options.items.push({ type: "image-pair", raw: value });
        break;
      case "--video":
        options.items.push({ type: "video", raw: value });
        break;
      case "--video-pair":
        options.items.push({ type: "video-pair", raw: value });
        break;
      case "--replace-image":
        options.replaceOps.push({ type: "image", raw: value });
        break;
      case "--replace-image-pair":
        options.replaceOps.push({ type: "image-pair", raw: value });
        break;
      case "--replace-image-win":
      case "--replace-image-left":
        options.replaceOps.push({ type: "image-left", raw: value, flag: key });
        break;
      case "--replace-image-linux":
      case "--replace-image-right":
        options.replaceOps.push({ type: "image-right", raw: value, flag: key });
        break;
      case "--replace-video":
        options.replaceOps.push({ type: "video", raw: value });
        break;
      case "--replace-video-pair":
        options.replaceOps.push({ type: "video-pair", raw: value });
        break;
      default:
        throw new Error(`Unknown option: ${key}`);
    }
  }

  const hasReplace = options.replaceOps.length > 0;
  const hasScene = Boolean(options.scene);
  const checkOnly = options.checkFiles.length > 0 && !options.board && !options.issue && !hasReplace && !hasScene;
  if (checkOnly) {
    return options;
  }

  if (!hasReplace && !hasScene) {
    throw new Error(
      "Specify at least one --replace-* operation or --scene + --title (or use --check-file for local media preflight)",
    );
  }
  if (hasScene && (!options.title || options.items.length === 0)) {
    throw new Error(
      "Scene block mode requires --title and at least one --image / --image-pair / --video / --video-pair",
    );
  }
  return options;
}

function validateLocalMediaFiles(filePaths) {
  for (const rawPath of filePaths) {
    const absPath = resolve(rawPath);
    const stat = statSync(absPath);
    const bytes = stat.size;
    if (bytes < MIN_MEDIA_BYTES) {
      throw new Error(`Media file is empty or too small (${bytes} B): ${rawPath}`);
    }
    const header = readFileSync(absPath).subarray(0, 16);
    const isPng =
      header.length >= 8 &&
      header[0] === 0x89 &&
      header[1] === 0x50 &&
      header[2] === 0x4e &&
      header[3] === 0x47;
    if (isPng) {
      throw new Error(`PNG is not allowed for visual boards; convert to WebP (q=82-85): ${rawPath}`);
    }
    const isWebm =
      header.length >= 4 &&
      header[0] === 0x1a &&
      header[1] === 0x45 &&
      header[2] === 0xdf &&
      header[3] === 0xa3;
    if (isWebm) {
      throw new Error(`WebM is not allowed for visual boards; convert to H.264 MP4: ${rawPath}`);
    }
    const gifMagic = header.length >= 6 ? header.subarray(0, 6).toString("ascii") : "";
    if (gifMagic === "GIF87a" || gifMagic === "GIF89a") {
      throw new Error(`GIF is not allowed for visual boards; convert to H.264 MP4: ${rawPath}`);
    }
    const isWebp =
      header.length >= 12 &&
      header.subarray(0, 4).toString("ascii") === "RIFF" &&
      header.subarray(8, 12).toString("ascii") === "WEBP";
    const isMp4 = header.length >= 8 && header.subarray(4, 8).toString("ascii") === "ftyp";

    if (isWebp) {
      if (bytes > IMAGE_HARD_LIMIT_BYTES) {
        throw new Error(`WebP exceeds 1 MiB hard limit (${(bytes / 1024).toFixed(1)} KB): ${rawPath}`);
      }
      if (bytes > IMAGE_SOFT_LIMIT_BYTES) {
        console.warn(`[warn] WebP exceeds 300 KB soft target (${(bytes / 1024).toFixed(1)} KB): ${rawPath}`);
      }
      console.log(`[ok] WebP ${(bytes / 1024).toFixed(1)} KB: ${rawPath}`);
      continue;
    }

    if (isMp4) {
      if (bytes > VIDEO_HARD_LIMIT_BYTES) {
        throw new Error(`MP4 exceeds 4 MiB hard limit (${(bytes / 1024 / 1024).toFixed(2)} MiB): ${rawPath}`);
      }
      if (bytes > VIDEO_SOFT_LIMIT_BYTES) {
        console.warn(`[warn] MP4 exceeds 1.5 MiB soft target (${(bytes / 1024 / 1024).toFixed(2)} MiB): ${rawPath}`);
      }
      console.log(`[ok] MP4 ${(bytes / 1024).toFixed(1)} KB: ${rawPath}`);
      continue;
    }

    throw new Error(
      `Unsupported media format (only WebP images and H.264 MP4 videos are allowed; PNG/WebM/GIF are blocked): ${rawPath}`,
    );
  }
}

function stripTomlComment(line) {
  let inDouble = false;
  let inSingle = false;
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i];
    if (ch === '"' && !inSingle && (i === 0 || line[i - 1] !== "\\")) {
      inDouble = !inDouble;
    } else if (ch === "'" && !inDouble) {
      inSingle = !inSingle;
    } else if (ch === "#" && !inDouble && !inSingle) {
      return line.slice(0, i);
    }
  }
  return line;
}

const VALID_MODES = new Set(["single-board", "hub-and-boards"]);

function parseTomlString(raw) {
  if (raw.length < 2) {
    return null;
  }
  if (raw.startsWith('"') && raw.endsWith('"')) {
    try {
      return JSON.parse(raw);
    } catch {
      return null;
    }
  }
  if (raw.startsWith("'") && raw.endsWith("'")) {
    const inner = raw.slice(1, -1);
    return inner.includes("'") ? null : inner;
  }
  return null;
}

function parseManifest(manifestPath) {
  const rawText = readFileSync(resolve(manifestPath), "utf8").replace(/\r\n/g, "\n");
  const lines = rawText.split("\n");
  const visualStatus = {
    issueTitle: "[Visual Status]",
    issueNumber: null,
    mode: "",
  };
  const boards = new Map();

  let currentSection = "";
  let currentBoard = null;

  function flushBoard() {
    if (currentBoard && currentBoard.id && currentBoard.issueNumber) {
      boards.set(currentBoard.id, {
        id: currentBoard.id,
        name: currentBoard.name || currentBoard.id,
        issueNumber: currentBoard.issueNumber,
      });
    }
    currentBoard = null;
  }

  for (const rawLine of lines) {
    const line = stripTomlComment(rawLine).trim();
    if (!line) {
      continue;
    }
    if (line.startsWith("[[") && line.endsWith("]]")) {
      flushBoard();
      currentSection = line.slice(2, -2).trim();
      if (currentSection === "visual_boards") {
        currentBoard = {};
      }
      continue;
    }
    if (line.startsWith("[") && line.endsWith("]")) {
      flushBoard();
      currentSection = line.slice(1, -1).trim();
      continue;
    }

    const eqIdx = line.indexOf("=");
    if (eqIdx === -1) {
      continue;
    }
    const key = line.slice(0, eqIdx).trim();
    const val = line.slice(eqIdx + 1).trim();

    if (currentSection === "visual_status") {
      if (key === "issue_title") {
        const parsed = parseTomlString(val);
        if (parsed !== null) visualStatus.issueTitle = parsed;
      } else if (key === "mode") {
        const parsed = parseTomlString(val);
        if (parsed === null || !VALID_MODES.has(parsed)) {
          throw new Error(
            `Invalid [visual_status].mode in ${manifestPath} (expected 'single-board' or 'hub-and-boards'): ${val}`,
          );
        }
        visualStatus.mode = parsed;
      } else if (key === "issue_number") {
        const m = val.match(/^(\d+)$/);
        if (m) visualStatus.issueNumber = Number(m[1]);
      }
    } else if (currentSection === "visual_boards" && currentBoard) {
      if (key === "id") {
        const parsed = parseTomlString(val);
        if (parsed) currentBoard.id = parsed;
      } else if (key === "name") {
        const parsed = parseTomlString(val);
        if (parsed) currentBoard.name = parsed;
      } else if (key === "issue_number") {
        const m = val.match(/^(\d+)$/);
        if (m) currentBoard.issueNumber = Number(m[1]);
      }
    }
  }
  flushBoard();

  const mode = visualStatus.mode || (boards.size > 0 ? "hub-and-boards" : "single-board");
  return { mode, visualStatus, boards };
}

function resolveTargetBoard(options) {
  if (options.issue) {
    return {
      id: options.board || `issue-${options.issue}`,
      name: options.board || `Issue #${options.issue}`,
      issueNumber: options.issue,
    };
  }

  const manifest = parseManifest(options.manifest);

  if (options.board && options.board !== "default") {
    const board = manifest.boards.get(options.board);
    if (!board) {
      const available = Array.from(manifest.boards.keys());
      const hint = available.length > 0 ? `available: ${available.join(", ")}` : "no [[visual_boards]] entries found";
      throw new Error(`Board '${options.board}' not found in ${options.manifest} (${hint})`);
    }
    return board;
  }

  if (manifest.mode === "hub-and-boards") {
    const available = Array.from(manifest.boards.keys()).join(", ");
    throw new Error(
      `hub-and-boards mode requires --board <id> (available: ${available || "none"}) or --issue <num>; do not post media to the hub overview issue`,
    );
  }

  if (!manifest.visualStatus.issueNumber) {
    throw new Error(
      `single-board mode requires [visual_status].issue_number in ${options.manifest} or explicit --issue <num>`,
    );
  }

  return {
    id: "default",
    name: manifest.visualStatus.issueTitle || "[Visual Status]",
    issueNumber: manifest.visualStatus.issueNumber,
  };
}

function parseGitHubRemote(remoteUrl) {
  const trimmed = remoteUrl.trim();
  const patterns = [
    /^https?:\/\/github\.com\/([^/\s]+\/[^/\s]+?)(?:\.git)?\/?$/i,
    /^git@github\.com:([^/\s]+\/[^/\s]+?)(?:\.git)?$/i,
    /^ssh:\/\/git@github\.com\/([^/\s]+\/[^/\s]+?)(?:\.git)?\/?$/i,
  ];
  for (const re of patterns) {
    const m = trimmed.match(re);
    if (m) {
      return m[1];
    }
  }
  return "";
}

function resolveRepo(explicitRepo) {
  if (explicitRepo) {
    return explicitRepo;
  }
  try {
    const out = execFileSync("gh", ["repo", "view", "--json", "nameWithOwner", "-q", ".nameWithOwner"], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    }).trim();
    if (/^[^/\s]+\/[^/\s]+$/.test(out)) {
      return out;
    }
  } catch {
    // Fall back to git remote origin below.
  }

  try {
    const origin = execFileSync("git", ["remote", "get-url", "origin"], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    }).trim();
    const parsed = parseGitHubRemote(origin);
    if (parsed) {
      return parsed;
    }
  } catch {
    // Fall through to explicit error.
  }

  throw new Error("Unable to infer GitHub repository via 'gh repo view' or 'git remote get-url origin'; pass --repo <owner/repo>");
}

function validateAssetUrl(url) {
  if (!new RegExp(`^${ASSET_URL_PATTERN}$`, "i").test(url)) {
    throw new Error(`Invalid media URL (must be a GitHub native user-attachments URL): ${url}`);
  }
}

function validatePureDisplayText(text, fieldName) {
  if (!text) {
    return;
  }
  const rules = [
    { name: "<details> collapsible tag", re: /<\/?details\b/i },
    { name: "environment noise (Lavapipe/Xvfb/Win2025)", re: /\b(Lavapipe|Xvfb|Win2025|Windows\s*2025)\b/i },
    { name: "PR or Spec reference", re: /\b(?:PR|Spec)\s*#\d+/i },
    { name: "ISO date stamp", re: /\b20\d{2}-\d{2}-\d{2}\b/ },
  ];
  for (const rule of rules) {
    if (rule.re.test(text)) {
      throw new Error(`${fieldName} violates pure-display rule (matched ${rule.name}): ${text}`);
    }
  }
}

function validateNoDuplicateAssetUrls(body) {
  const matcher = new RegExp(ASSET_URL_PATTERN, "gi");
  const counts = new Map();
  for (const match of body.matchAll(matcher)) {
    const url = match[0].toLowerCase();
    counts.set(url, (counts.get(url) || 0) + 1);
  }
  const duplicates = [];
  for (const [url, count] of counts.entries()) {
    if (count > 1) {
      duplicates.push(`${url} (${count} times)`);
    }
  }
  if (duplicates.length > 0) {
    throw new Error(`Duplicate media URLs detected in board body: ${duplicates.join("; ")}`);
  }
}

function parseTriple(raw, flagName, allowEmptyCaption = false) {
  const parts = raw.split("|").map((s) => s.trim());
  if (parts.length !== 3 || !parts[0] || !parts[2] || (!allowEmptyCaption && !parts[1])) {
    throw new Error(`Invalid ${flagName} format (expected 'Name|Caption|URL'): ${raw}`);
  }
  validatePureDisplayText(parts[0], `${flagName} name`);
  validatePureDisplayText(parts[1], `${flagName} caption`);
  validateAssetUrl(parts[2]);
  return { name: parts[0], caption: parts[1], url: parts[2] };
}

function parseQuadPair(raw, flagName, platforms, allowEmptyCaption = false) {
  const parts = raw.split("|").map((s) => s.trim());
  if (parts.length !== 4 || !parts[0] || !parts[2] || !parts[3] || (!allowEmptyCaption && !parts[1])) {
    throw new Error(
      `Invalid ${flagName} format (expected 'Name|Caption|${platforms[0]}_URL|${platforms[1]}_URL'): ${raw}`,
    );
  }
  validatePureDisplayText(parts[0], `${flagName} name`);
  validatePureDisplayText(parts[1], `${flagName} caption`);
  validateAssetUrl(parts[2]);
  validateAssetUrl(parts[3]);
  if (parts[2].toLowerCase() === parts[3].toLowerCase()) {
    throw new Error(`${flagName} ${platforms[0]} and ${platforms[1]} URLs are identical: ${parts[2]}`);
  }
  return { name: parts[0], caption: parts[1], leftUrl: parts[2], rightUrl: parts[3] };
}

function escapeRegExp(text) {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function detectLanguage(options, existingBody = "") {
  if (options.lang) {
    return options.lang;
  }
  if (existingBody && HAN_RE.test(existingBody)) {
    return "zh";
  }
  if (options.title && HAN_RE.test(options.title)) {
    return "zh";
  }
  for (const item of options.items) {
    if (HAN_RE.test(item.raw)) {
      return "zh";
    }
  }
  return "en";
}

function formatCaptionLine(name, caption, lang) {
  return lang === "zh" ? `**${name}**${FULLWIDTH_COLON}${caption}` : `**${name}**: ${caption}`;
}

function formatPlatformSuffix(name, platform, lang) {
  return lang === "zh"
    ? `${name}${FULLWIDTH_LPAREN}${platform}${FULLWIDTH_RPAREN}`
    : `${name} (${platform})`;
}

function renderDualPlatformTable(name, leftUrl, rightUrl, platforms) {
  const [left, right] = platforms;
  return [
    `| ${left} | ${right} |`,
    "| :---: | :---: |",
    `| ![${name} - ${left}](${leftUrl}) | ![${name} - ${right}](${rightUrl}) |`,
  ].join("\n");
}

function buildItemMatcher(labelPattern, bodyPattern) {
  return new RegExp(
    `(\\*\\*${labelPattern}\\*\\*(?:${FULLWIDTH_COLON}|:\\s*))([^\\n]+)(\\n\\n)${bodyPattern}`,
    "i",
  );
}

function replaceSingleItem(body, raw, isVideo) {
  const { name, caption, url } = parseTriple(raw, isVideo ? "--replace-video" : "--replace-image", true);
  const mediaPattern = isVideo ? ASSET_URL_PATTERN : `!\\[[^\\]]*\\]\\(${ASSET_URL_PATTERN}\\)`;
  const matcher = buildItemMatcher(escapeRegExp(name), `(${mediaPattern})`);

  if (!matcher.test(body)) {
    throw new Error(`Could not find ${isVideo ? "video" : "image"} item '**${name}**' in board body`);
  }

  return body.replace(matcher, (_full, prefix, oldCaption, sep) => {
    const finalCaption = caption || oldCaption;
    const finalMedia = isVideo ? url : `![${name}](${url})`;
    return `${prefix}${finalCaption}${sep}${finalMedia}`;
  });
}

function replaceDualPlatformImage(body, raw, mode, platforms, flagName) {
  const [left, right] = platforms;
  const escapedLeft = escapeRegExp(left);
  const escapedRight = escapeRegExp(right);
  const cellPattern = `(?:!\\[[^\\]]*\\]\\(${ASSET_URL_PATTERN}\\)|_[^|\\n]+_)`;
  const tableHeaderPattern =
    `\\|\\s*${escapedLeft}\\s*\\|\\s*${escapedRight}\\s*\\|\\n` +
    `\\|[^\\n]+\\|\\n` +
    `\\|\\s*`;

  if (mode === "image-pair") {
    const { name, caption, leftUrl, rightUrl } = parseQuadPair(raw, "--replace-image-pair", platforms, true);
    const tablePattern = `${tableHeaderPattern}${cellPattern}\\s*\\|\\s*${cellPattern}\\s*\\|`;
    const matcher = buildItemMatcher(escapeRegExp(name), `(${tablePattern})`);
    if (!matcher.test(body)) {
      throw new Error(`Could not find dual-platform (${left}/${right}) image table for '**${name}**'`);
    }
    return body.replace(matcher, (_full, prefix, oldCaption, sep) => {
      const finalCaption = caption || oldCaption;
      return `${prefix}${finalCaption}${sep}${renderDualPlatformTable(name, leftUrl, rightUrl, platforms)}`;
    });
  }

  const isLeft = mode === "image-left";
  const { name, caption, url } = parseTriple(raw, flagName || (isLeft ? "--replace-image-left" : "--replace-image-right"), true);
  const matcher = buildItemMatcher(
    escapeRegExp(name),
    `(${tableHeaderPattern})(${cellPattern})(\\s*\\|\\s*)(${cellPattern})(\\s*\\|)`,
  );
  if (!matcher.test(body)) {
    throw new Error(`Could not find dual-platform (${left}/${right}) image table for '**${name}**'`);
  }
  return body.replace(matcher, (_full, prefix, oldCaption, sep, tableHeader, oldLeft, mid, oldRight, suffix) => {
    const finalCaption = caption || oldCaption;
    const newLeft = isLeft ? `![${name} - ${left}](${url})` : oldLeft;
    const newRight = isLeft ? oldRight : `![${name} - ${right}](${url})`;
    return `${prefix}${finalCaption}${sep}${tableHeader}${newLeft}${mid}${newRight}${suffix}`;
  });
}

function replaceSingleVideoForPlatform(body, name, platform, caption, url) {
  const escapedName = escapeRegExp(name);
  const escapedPlatform = escapeRegExp(platform);
  const suffixPattern = `(?:${FULLWIDTH_LPAREN}${escapedPlatform}${FULLWIDTH_RPAREN}|\\s*\\(${escapedPlatform}\\))`;
  const matcher = buildItemMatcher(`${escapedName}${suffixPattern}`, `(${ASSET_URL_PATTERN})`);
  if (!matcher.test(body)) {
    throw new Error(`Could not find video item for '**${name}**' (${platform}) in board body`);
  }
  return body.replace(matcher, (_full, prefix, oldCaption, sep) => {
    const finalCaption = caption || oldCaption;
    return `${prefix}${finalCaption}${sep}${url}`;
  });
}

function replaceDualPlatformVideo(body, raw, platforms) {
  const { name, caption, leftUrl, rightUrl } = parseQuadPair(raw, "--replace-video-pair", platforms, true);
  let next = replaceSingleVideoForPlatform(body, name, platforms[0], caption, leftUrl);
  next = replaceSingleVideoForPlatform(next, name, platforms[1], caption, rightUrl);
  return next;
}

function buildSceneBlock(options, lang) {
  validatePureDisplayText(options.title, "--title");
  const lines = [`<!-- SCENE_START:${options.scene} -->`, `## ${options.title}`];

  for (const item of options.items) {
    switch (item.type) {
      case "image": {
        const { name, caption, url } = parseTriple(item.raw, "--image", false);
        lines.push("", formatCaptionLine(name, caption, lang), "", `![${name}](${url})`);
        break;
      }
      case "image-pair": {
        const { name, caption, leftUrl, rightUrl } = parseQuadPair(
          item.raw,
          "--image-pair",
          options.platforms,
          false,
        );
        lines.push(
          "",
          formatCaptionLine(name, caption, lang),
          "",
          renderDualPlatformTable(name, leftUrl, rightUrl, options.platforms),
        );
        break;
      }
      case "video": {
        const { name, caption, url } = parseTriple(item.raw, "--video", false);
        lines.push("", formatCaptionLine(name, caption, lang), "", url);
        break;
      }
      case "video-pair": {
        const { name, caption, leftUrl, rightUrl } = parseQuadPair(
          item.raw,
          "--video-pair",
          options.platforms,
          false,
        );
        const leftName = formatPlatformSuffix(name, options.platforms[0], lang);
        const rightName = formatPlatformSuffix(name, options.platforms[1], lang);
        lines.push(
          "",
          formatCaptionLine(leftName, caption, lang),
          "",
          leftUrl,
          "",
          formatCaptionLine(rightName, caption, lang),
          "",
          rightUrl,
        );
        break;
      }
      default:
        throw new Error(`Unknown media item type: ${item.type}`);
    }
  }

  lines.push(`<!-- SCENE_END:${options.scene} -->`);
  return lines.join("\n");
}

function upsertSceneBlock(body, sceneId, block) {
  const startMarker = `<!-- SCENE_START:${sceneId} -->`;
  const endMarker = `<!-- SCENE_END:${sceneId} -->`;
  const startIdx = body.indexOf(startMarker);
  const endIdx = body.indexOf(endMarker);

  if (startIdx !== -1 && endIdx !== -1 && endIdx > startIdx) {
    return body.slice(0, startIdx) + block + body.slice(endIdx + endMarker.length);
  }
  return body.trimEnd() + "\n\n" + block + "\n";
}

function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.help) {
    printUsage();
    return;
  }

  if (options.checkFiles.length > 0) {
    validateLocalMediaFiles(options.checkFiles);
    if (!options.board && !options.issue && options.replaceOps.length === 0 && !options.scene) {
      return;
    }
  }

  if (!options.dryRun && !options.qaChecked) {
    throw new Error(
      "Visual QA confirmation required: pass --qa-checked after visually verifying all 6 Capture-as-QA gates (or use --dry-run to preview)",
    );
  }

  const target = resolveTargetBoard(options);

  if (options.dryRun && options.scene && options.replaceOps.length === 0) {
    const lang = detectLanguage(options);
    const previewBlock = buildSceneBlock(options, lang);
    validateNoDuplicateAssetUrls(previewBlock);
    console.log(`[dry-run] Target board: #${target.issueNumber} (${target.name})`);
    console.log(previewBlock);
    return;
  }

  const repo = resolveRepo(options.repo);
  let body = execFileSync(
    "gh",
    ["issue", "view", String(target.issueNumber), "-R", repo, "--json", "body", "-q", ".body"],
    { encoding: "utf8" },
  ).replace(/\r\n/g, "\n");

  for (const op of options.replaceOps) {
    switch (op.type) {
      case "image":
        body = replaceSingleItem(body, op.raw, false);
        break;
      case "video":
        body = replaceSingleItem(body, op.raw, true);
        break;
      case "image-pair":
      case "image-left":
      case "image-right":
        body = replaceDualPlatformImage(body, op.raw, op.type, options.platforms, op.flag);
        break;
      case "video-pair":
        body = replaceDualPlatformVideo(body, op.raw, options.platforms);
        break;
      default:
        throw new Error(`Unknown replacement operation: ${op.type}`);
    }
  }

  if (options.scene) {
    const lang = detectLanguage(options, body);
    body = upsertSceneBlock(body, options.scene, buildSceneBlock(options, lang));
  }

  validateNoDuplicateAssetUrls(body);

  if (options.dryRun) {
    console.log(`[dry-run] Target board: #${target.issueNumber} (${target.name})`);
    console.log(body);
    return;
  }

  execFileSync("gh", ["issue", "edit", String(target.issueNumber), "-R", repo, "--body", body], {
    encoding: "utf8",
  });
  console.log(`Updated visual board #${target.issueNumber} (${target.id}) in ${repo}`);
}

try {
  main();
} catch (err) {
  console.error(`[sync-visual-board] Error: ${err.message}`);
  process.exit(1);
}