/**
 * Line-by-line translation helpers, extracted from the Translate
 * page so the regex + dispatch logic can be unit-tested independently
 * of Svelte's runtime and the Tauri IPC layer.
 *
 * The Translate page wires `runTranslate` (Tauri IPC) into
 * `translateLines` via the `translateLine` callback so the IPC
 * dependency stays at the route layer where the language pair
 * state lives, while the splitting / bypass / re-assembly
 * concerns live here where they can be tested in isolation.
 */

/** A line shaped like a Rust tracing / generic ISO 8601 log
 *  entry — timestamp followed by a log level. These get bypassed
 *  because feeding them to the LLM either returns the line
 *  unchanged or invents a "translation" of the timestamp /
 *  identifier portion. */
export const LOG_LINE_RE =
  /^\s*\d{4}-\d{2}-\d{2}T\S+\s+(INFO|WARN|ERROR|DEBUG|TRACE)\b/;

/** A line composed entirely of code punctuation (closing braces,
 *  separators). `}`, `};`, `  )  ` etc. Sending these to the LLM
 *  is pure waste — there is no semantic content to translate. */
export const PUNCT_ONLY_RE = /^[\s})\]([{;,.]*$/;

/** Decide whether a single line should bypass the LLM entirely
 *  in line-by-line mode. The line is then emitted verbatim in
 *  the output. */
export function shouldBypassLine(line: string): boolean {
  if (!line.trim()) return true;
  if (LOG_LINE_RE.test(line)) return true;
  if (PUNCT_ONLY_RE.test(line)) return true;
  return false;
}

/** Split a line into `(leading whitespace, content)` so the caller
 *  can strip indent before invoking the LLM and re-prepend it on
 *  the result. Keeps per-line indentation intact across the
 *  translation round trip. */
export function splitLeadingWs(line: string): { leading: string; content: string } {
  const m = line.match(/^(\s*)([\s\S]*)$/);
  return {
    leading: m ? m[1] : '',
    content: m ? m[2] : line,
  };
}

/** Per-line translation outcome the caller hands back to
 *  `translateLines`. Modelled after the relevant TaskResult fields
 *  so the route layer can extract whichever envelope shape the IPC
 *  returns without leaking it here. */
export interface LineTranslation {
  /** Translated text (already stripped of leading/trailing
   *  whitespace and any embedded newlines collapsed). */
  text: string;
  /** Provider id that handled this line, if available. */
  provider: string | null;
  /** Whether this line went through a cloud provider. */
  viaCloud: boolean;
  /** Display name of the model that translated this line, if known. */
  model?: string | null;
}

/** Aggregate result of `translateLines`. */
export interface LinesResult {
  /** Final reassembled string with original newline count
   *  preserved. */
  output: string;
  /** Provider that handled the first non-bypassed line. Surfaced
   *  in the UI as the "engine that did the work" — using the
   *  first non-bypassed line is intentional: the first line is
   *  the most likely to be representative prose. */
  firstProvider: string | null;
  /** Cloud flag from the first non-bypassed line, matching
   *  `firstProvider`. */
  firstViaCloud: boolean;
  /** Model of the first non-bypassed line, matching `firstProvider`. */
  firstModel: string | null;
  /** Number of lines that were actually sent to the translator
   *  (after bypass filtering). Caller can use this for analytics
   *  or to decide whether to record history. */
  translatedCount: number;
}

/** Earlier `[source, translation]` pairs of the same input, in
 *  reading order. Passed to each line's translator call so a
 *  context-aware engine (the built-in PLaMo engine) reads every line
 *  with the lines above it, instead of translating it blind. */
export type LineHistory = ReadonlyArray<readonly [string, string]>;

/** Prompt cost of `s`, as the engine sizes requests
 *  (`translate_plan::cost`): ASCII 1, other characters 3. */
export function cost(s: string): number {
  let n = 0;
  for (const ch of s) n += ch.charCodeAt(0) < 128 ? 1 : 3;
  return n;
}

/** Largest part of a line sent in one request, in {@link cost} units
 *  (`translate_plan::LATER_PART`). A request holds one part plus the
 *  parts before it as history, so a line of any length translates
 *  without overflowing the model's context or its output budget. */
export const MAX_PART = 600;

/** History handed to each request, in {@link cost} units
 *  (`translate_plan::HISTORY`; the engine trims to the same budget,
 *  trimming here keeps the IPC payload from growing with the text). */
export const HISTORY_BUDGET = 6000;

/** Places a sentence too long for one part may be cut, best first. */
const SOFT_BREAKS = [/[、，,;；:：]\s*/g, /\s+/g];

/** Cut `text` (one sentence) into pieces of at most `max` cost,
 *  preferring a comma or a space near the end of each piece. One pass
 *  over the text: each piece looks only at its own prefix. */
function cutSentence(text: string, max: number): string[] {
  const out: string[] = [];
  let start = 0;
  while (start < text.length) {
    // Longest prefix from `start` within the budget, by code point.
    let end = start;
    let used = 0;
    while (end < text.length) {
      const ch = String.fromCodePoint(text.codePointAt(end)!);
      if (used + cost(ch) > max) break;
      used += cost(ch);
      end += ch.length;
    }
    if (end >= text.length) {
      out.push(text.slice(start));
      break;
    }
    const head = text.slice(start, end);
    let cut = head.length;
    for (const re of SOFT_BREAKS) {
      let last = -1;
      for (const m of head.matchAll(re)) if ((m.index ?? 0) + m[0].length < head.length) last = (m.index ?? 0) + m[0].length;
      // Only a break past the first third: tiny pieces lose context.
      if (last > head.length / 3) {
        cut = last;
        break;
      }
    }
    out.push(head.slice(0, cut));
    start += cut;
  }
  return out;
}

/** Split one line into parts of at most `max` cost at sentence ends
 *  (several short sentences share a part). Joining the parts gives the
 *  line back. A line within the budget is one part. */
export function splitLine(line: string, max = MAX_PART): string[] {
  if (cost(line) <= max) return [line];
  const sentences = Array.from(new Intl.Segmenter(undefined, { granularity: 'sentence' }).segment(line), (s) => s.segment);
  const parts: string[] = [];
  let part = '';
  for (const sentence of sentences.flatMap((s) => (cost(s) > max ? cutSentence(s, max) : [s]))) {
    if (part && cost(part) + cost(sentence) > max) {
      parts.push(part);
      part = '';
    }
    part += sentence;
  }
  if (part) parts.push(part);
  return parts;
}

/** Separator between the translations of a line's parts: none for
 *  scripts written without spaces between sentences. */
export function partJoiner(targetLanguage: string): string {
  return /^(ja|zh|yue)(-|$)/i.test(targetLanguage) ? '' : ' ';
}

/** Drop the oldest pairs until the history fits in `budget`
 *  (`translate_plan::trim_history`). */
export function trimHistory(history: Array<readonly [string, string]>, budget = HISTORY_BUDGET): void {
  let total = history.reduce((n, [s, t]) => n + cost(s) + cost(t), 0);
  while (history.length > 0 && total > budget) {
    const [s, t] = history.shift()!;
    total -= cost(s) + cost(t);
  }
}

/** Translate an input string line-by-line.
 *
 * - Blank lines: emitted verbatim, no IPC call
 * - Lines matching `shouldBypassLine`: emitted verbatim, no IPC
 *   call
 * - Other lines: leading whitespace stripped, content sent through
 *   `translateLine` together with the lines translated so far,
 *   result has the original leading whitespace re-prepended
 *
 * Per-line `translateLine` failures fall back to the original
 * line content (NOT the trimmed content) so the user sees the
 * source untranslated rather than a hole in the output.
 *
 * @param text          input string with `\n` separators
 * @param translateLine async callback per line, given the line and
 *                      a snapshot of the earlier translated lines;
 *                      the route layer wires this to `runTranslate`
 * @param onProgress    optional progress callback fired after each
 *                      translated line; `done` excludes bypassed
 *                      lines so the count matches `total`
 */
export async function translateLines(
  text: string,
  translateLine: (line: string, history: LineHistory) => Promise<LineTranslation>,
  onProgress?: (done: number, total: number) => void,
  joiner = ' ',
): Promise<LinesResult> {
  // Split on the literal `\n` (not splitlines) so the rejoin
  // below faithfully reproduces the original separator count
  // — including a possible trailing empty entry from a final
  // newline in the input.
  const lines = text.split('\n');
  const out: string[] = new Array(lines.length);
  // Each line's parts, or null for a line passed through.
  const plans = lines.map((line) => (shouldBypassLine(line) ? null : splitLine(splitLeadingWs(line).content)));
  const total = plans.reduce((n, parts) => n + (parts?.length ?? 0), 0);
  let done = 0;
  let lineCount = 0;
  let firstProvider: string | null = null;
  let firstViaCloud = false;
  let firstModel: string | null = null;
  let firstSet = false;
  let firstError: unknown = null;
  const history: Array<readonly [string, string]> = [];

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    const parts = plans[i];
    if (!parts) {
      out[i] = line;
      continue;
    }
    const { leading } = splitLeadingWs(line);
    const translated: string[] = [];
    for (const part of parts) {
      const source = part.trim();
      try {
        const translation = await translateLine(source, history.slice());
        translated.push(translation.text);
        if (translation.text.trim()) {
          history.push([source, translation.text]);
          trimHistory(history);
        }
        if (!firstSet) {
          firstProvider = translation.provider;
          firstViaCloud = translation.viaCloud;
          firstModel = translation.model ?? null;
          firstSet = true;
        }
      } catch (e) {
        // A failed part keeps its source: no hole in the output.
        firstError ??= e;
        translated.push(source);
      }
      done += 1;
      onProgress?.(done, total);
    }
    out[i] = `${leading}${translated.filter((t) => t).join(joiner)}`;
    lineCount += 1;
  }

  // Nothing translated: the failure, not the source passed off as a result.
  if (!firstSet && firstError !== null) throw firstError;

  return {
    output: out.join('\n'),
    firstProvider,
    firstViaCloud,
    firstModel,
    translatedCount: lineCount,
  };
}
