import { parseScript } from './parser';
import { removeReaderRichText, splitReaderText } from './reader-text';
import { translateText } from './text-variables';
import { nativeBoolean } from './values';

export interface SearchLine {
  index: number;
  line: number;
  speaker: string;
  text: string;
}

/** Bound to the physical script, so a cached search never seeks into a changed script. */
export function searchScriptIdentity(script: string): string {
  let hash = 2166136261;
  let secondary = 5381;
  for (let i = 0; i < script.length; i++) {
    hash = Math.imul(hash ^ script.charCodeAt(i), 16777619);
    secondary = Math.imul(secondary, 33) ^ script.charCodeAt(i);
  }
  return `${script.length}:${hash >>> 0}:${secondary >>> 0}`;
}

/** Use the playback parser, including continuations, substitutions and authored line IDs.
 * All branches are searchable; seeking still pauses at unresolved choices. */
export function searchableLines(script: string, variables: Record<string, unknown>): SearchLine[] {
  const plain = (value: unknown) =>
    removeReaderRichText(translateText(value, variables, '博士')).replace(/\\n/g, '\n');
  const lines: SearchLine[] = [];
  let multiline: SearchLine | undefined;
  parseScript(script, variables).forEach((command, index) => {
    const { name, params: p, text, line } = command;
    let body = '';
    switch (name) {
      case 'dialog':
      case 'multiline':
      case 'aside':
        body = plain(text);
        break;
      case 'subtitle':
      case 'sticker':
        body = plain(p.text);
        break;
      case 'spellsticker':
      case 'animtext':
        body = [...splitReaderText(translateText(text, variables, '博士')).values()]
          .map(plain)
          .join('\n');
        break;
      case 'decision':
        body = plain(p.options).split(';').join(' / ');
        break;
      default:
        return;
    }
    if (!body.trim()) return;
    if (name === 'multiline' && multiline) multiline.text += body;
    else {
      const row = {
        index,
        line,
        speaker: ['dialog', 'multiline'].includes(name) ? plain(p.name).trim() : '',
        text: body,
      };
      lines.push(row);
      multiline = name === 'multiline' ? row : undefined;
    }
    if (name === 'multiline' && nativeBoolean(p.end ?? false)) multiline = undefined;
  });
  return lines;
}
