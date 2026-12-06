interface YamlLine {
  indent: number;
  text: string;
  raw: string;
}

function stripComment(line: string): string {
  let quote: "'" | '"' | null = null;
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i];
    if (quote === '"') {
      if (ch === "\\") {
        i += 1;
        continue;
      }
      if (ch === '"') quote = null;
    } else if (quote === "'") {
      if (ch === "'" && line[i + 1] === "'") {
        i += 1;
        continue;
      }
      if (ch === "'") quote = null;
    } else {
      if (ch === '"' || ch === "'") quote = ch;
      else if (ch === "#" && (i === 0 || /\s/.test(line[i - 1]))) {
        return line.slice(0, i).trimEnd();
      }
    }
  }
  return line.trimEnd();
}

function splitFlowItems(inner: string): string[] {
  const items: string[] = [];
  let quote: "'" | '"' | null = null;
  let depth = 0;
  let start = 0;

  for (let i = 0; i < inner.length; i += 1) {
    const ch = inner[i];
    if (quote === '"') {
      if (ch === "\\") {
        i += 1;
        continue;
      }
      if (ch === '"') quote = null;
      continue;
    }
    if (quote === "'") {
      if (ch === "'" && inner[i + 1] === "'") {
        i += 1;
        continue;
      }
      if (ch === "'") quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") quote = ch;
    else if (ch === "[" || ch === "{") depth += 1;
    else if (ch === "]" || ch === "}") depth -= 1;
    else if (ch === "," && depth === 0) {
      const part = inner.slice(start, i).trim();
      if (part) items.push(part);
      start = i + 1;
    }
  }

  const tail = inner.slice(start).trim();
  if (tail) items.push(tail);
  return items;
}

function findUnquotedColon(text: string): number {
  let quote: "'" | '"' | null = null;
  let depth = 0;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    if (quote === '"') {
      if (ch === "\\") {
        i += 1;
        continue;
      }
      if (ch === '"') quote = null;
      continue;
    }
    if (quote === "'") {
      if (ch === "'" && text[i + 1] === "'") {
        i += 1;
        continue;
      }
      if (ch === "'") quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") quote = ch;
    else if (ch === "[" || ch === "{") depth += 1;
    else if (ch === "]" || ch === "}") depth -= 1;
    else if (ch === ":" && depth === 0 && (i + 1 === text.length || /\s/.test(text[i + 1]))) {
      return i;
    }
  }
  return -1;
}

function unquoteKey(rawKey: string): string {
  const trimmed = rawKey.trim();
  if ((trimmed.startsWith('"') && trimmed.endsWith('"')) || (trimmed.startsWith("'") && trimmed.endsWith("'"))) {
    return String(parseScalar(trimmed));
  }
  return trimmed;
}

function parseScalar(rawValue: string): unknown {
  const value = rawValue.trim();
  if (!value || value === "null" || value === "Null" || value === "NULL" || value === "~") return null;
  if (value === "true" || value === "True" || value === "TRUE") return true;
  if (value === "false" || value === "False" || value === "FALSE") return false;

  if (value.startsWith('"') && value.endsWith('"') && value.length >= 2) {
    try {
      return JSON.parse(value) as string;
    } catch {
      return value.slice(1, -1);
    }
  }

  if (value.startsWith("'") && value.endsWith("'") && value.length >= 2) {
    return value.slice(1, -1).replace(/''/g, "'");
  }

  if (value.startsWith("[") && value.endsWith("]")) {
    const inner = value.slice(1, -1).trim();
    return inner ? splitFlowItems(inner).map((item) => parseScalar(item)) : [];
  }

  if (value.startsWith("{") && value.endsWith("}")) {
    const inner = value.slice(1, -1).trim();
    if (!inner) return {};
    const record: Record<string, unknown> = {};
    for (const entry of splitFlowItems(inner)) {
      const colonIndex = findUnquotedColon(entry);
      if (colonIndex <= 0) throw new Error("Invalid flow mapping entry");
      record[unquoteKey(entry.slice(0, colonIndex))] = parseScalar(entry.slice(colonIndex + 1));
    }
    return record;
  }

  if (/^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?$/.test(value)) {
    const parsed = Number(value);
    if (Number.isFinite(parsed)) return parsed;
  }

  return value;
}

function parseBlockScalar(
  rawLines: string[],
  startIndex: number,
  parentIndent: number,
  indicator: string,
): { value: string; nextIndex: number } {
  const folded = indicator.startsWith(">");
  const chomp = indicator.endsWith("-") ? "strip" : indicator.endsWith("+") ? "keep" : "clip";
  const collected: string[] = [];
  let blockIndent: number | null = null;
  let index = startIndex;

  while (index < rawLines.length) {
    const raw = rawLines[index];
    const trimmed = raw.trim();
    if (!trimmed) {
      collected.push("");
      index += 1;
      continue;
    }
    const indent = raw.search(/\S/);
    if (indent <= parentIndent) break;
    if (blockIndent === null) blockIndent = indent;
    collected.push(raw.slice(Math.min(blockIndent, raw.length)));
    index += 1;
  }

  while (collected.length > 0 && collected[collected.length - 1] === "" && chomp !== "keep") {
    collected.pop();
  }

  let text = folded
    ? collected.reduce<string>((acc, line, idx) => {
        if (idx === 0) return line;
        if (line === "" || collected[idx - 1] === "") return `${acc}\n${line}`;
        return `${acc} ${line}`;
      }, "")
    : collected.join("\n");

  if (chomp === "clip" && text.length > 0) text += "\n";
  return { value: text, nextIndex: index };
}

function isBlockScalarIndicator(value: string): boolean {
  return /^[|>][+-]?$/.test(value.trim());
}

function parseBlock(
  lines: YamlLine[],
  rawLines: string[],
  rawLineIndices: number[],
  startIndex: number,
  expectedIndent: number,
): { value: unknown; nextIndex: number } {
  if (startIndex >= lines.length) return { value: null, nextIndex: startIndex };
  const first = lines[startIndex];
  if (first.indent < expectedIndent) return { value: null, nextIndex: startIndex };

  if (first.text === "-" || first.text.startsWith("- ")) {
    const items: unknown[] = [];
    let index = startIndex;
    const seqIndent = first.indent;

    while (index < lines.length) {
      const current = lines[index];
      if (current.indent < seqIndent) break;
      if (current.indent > seqIndent) throw new Error("Unexpected indentation in sequence");
      if (!(current.text === "-" || current.text.startsWith("- "))) break;

      const rest = current.text.slice(1).trim();
      if (!rest) {
        const next = lines[index + 1];
        if (next && next.indent > seqIndent) {
          const child = parseBlock(lines, rawLines, rawLineIndices, index + 1, next.indent);
          items.push(child.value);
          index = child.nextIndex;
        } else {
          items.push(null);
          index += 1;
        }
        continue;
      }

      if (isBlockScalarIndicator(rest)) {
        const scalar = parseBlockScalar(rawLines, rawLineIndices[index] + 1, seqIndent, rest);
        items.push(scalar.value);
        index = advancePastRawIndex(rawLineIndices, index + 1, scalar.nextIndex);
        continue;
      }

      const colonIndex = findUnquotedColon(rest);
      if (colonIndex > 0) {
        const inlineIndent = seqIndent + 2;
        const synthetic: YamlLine = { indent: inlineIndent, text: rest, raw: current.raw };
        const patchedLines = [synthetic, ...lines.slice(index + 1)];
        const patchedRawIndices = [rawLineIndices[index], ...rawLineIndices.slice(index + 1)];
        const objResult = parseMapping(patchedLines, rawLines, patchedRawIndices, 0, inlineIndent);
        items.push(objResult.value);
        index = index + objResult.nextIndex;
        continue;
      }

      items.push(parseScalar(rest));
      index += 1;
    }

    return { value: items, nextIndex: index };
  }

  if (findUnquotedColon(first.text) > 0) {
    return parseMapping(lines, rawLines, rawLineIndices, startIndex, first.indent);
  }

  return { value: parseScalar(first.text), nextIndex: startIndex + 1 };
}

function advancePastRawIndex(rawLineIndices: number[], startIndex: number, targetRawIndex: number): number {
  let index = startIndex;
  while (index < rawLineIndices.length && rawLineIndices[index] < targetRawIndex) {
    index += 1;
  }
  return index;
}

function parseMapping(
  lines: YamlLine[],
  rawLines: string[],
  rawLineIndices: number[],
  startIndex: number,
  mapIndent: number,
): { value: Record<string, unknown>; nextIndex: number } {
  const result: Record<string, unknown> = {};
  let index = startIndex;

  while (index < lines.length) {
    const current = lines[index];
    if (current.indent < mapIndent) break;
    if (current.indent > mapIndent) throw new Error("Unexpected indentation in mapping");
    if (current.text === "-" || current.text.startsWith("- ")) break;

    const colonIndex = findUnquotedColon(current.text);
    if (colonIndex <= 0) throw new Error("Expected mapping key");

    const key = unquoteKey(current.text.slice(0, colonIndex));
    const rest = current.text.slice(colonIndex + 1).trim();

    if (!rest) {
      const next = lines[index + 1];
      if (next && (next.indent > mapIndent || (next.indent === mapIndent && (next.text === "-" || next.text.startsWith("- "))))) {
        const child = parseBlock(lines, rawLines, rawLineIndices, index + 1, next.indent);
        result[key] = child.value;
        index = child.nextIndex;
      } else {
        result[key] = null;
        index += 1;
      }
      continue;
    }

    if (isBlockScalarIndicator(rest)) {
      const scalar = parseBlockScalar(rawLines, rawLineIndices[index] + 1, mapIndent, rest);
      result[key] = scalar.value;
      index = advancePastRawIndex(rawLineIndices, index + 1, scalar.nextIndex);
      continue;
    }

    result[key] = parseScalar(rest);
    index += 1;
  }

  return { value: result, nextIndex: index };
}

function parseYamlDocument(rawLines: string[]): unknown {
  const lines: YamlLine[] = [];
  const rawLineIndices: number[] = [];

  for (let i = 0; i < rawLines.length; i += 1) {
    const cleaned = stripComment(rawLines[i]);
    if (!cleaned.trim()) continue;
    const indent = cleaned.search(/\S/);
    lines.push({ indent, text: cleaned.trim(), raw: rawLines[i] });
    rawLineIndices.push(i);
  }

  if (lines.length === 0) return null;
  const parsed = parseBlock(lines, rawLines, rawLineIndices, 0, 0);
  if (parsed.nextIndex < lines.length) {
    throw new Error("Unexpected trailing YAML content");
  }
  return parsed.value;
}

/**
 * Parses YAML text (single or multi-document) into plain JS values for structured preview.
 */
export function parseYaml(source: string): { documents: unknown[] } {
  const normalized = source.replace(/\r\n?/g, "\n");
  const allLines = normalized.split("\n");
  const docChunks: string[][] = [];
  let currentChunk: string[] = [];
  let hasStarted = false;

  for (const line of allLines) {
    const trimmed = stripComment(line).trim();
    if (trimmed === "---") {
      if (hasStarted && currentChunk.some((item) => stripComment(item).trim().length > 0)) {
        docChunks.push(currentChunk);
      }
      currentChunk = [];
      hasStarted = true;
      continue;
    }
    if (trimmed === "...") {
      if (currentChunk.some((item) => stripComment(item).trim().length > 0)) {
        docChunks.push(currentChunk);
      }
      currentChunk = [];
      hasStarted = false;
      continue;
    }
    hasStarted = true;
    currentChunk.push(line);
  }

  if (currentChunk.some((item) => stripComment(item).trim().length > 0)) {
    docChunks.push(currentChunk);
  }

  const documents = docChunks.map((chunk) => parseYamlDocument(chunk));
  return { documents };
}
