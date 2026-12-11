// Modified for Dok from Terax by Crynta. See NOTICE.
import {
  addCursorAbove,
  addCursorBelow,
  copyLineDown,
  copyLineUp,
  cursorMatchingBracket,
  deleteLine,
  indentLess,
  indentMore,
  insertBlankLine,
  moveLineDown,
  moveLineUp,
  selectLine,
  toggleBlockComment,
  toggleLineComment,
  undoSelection,
} from "@codemirror/commands";
import { foldCode, unfoldCode } from "@codemirror/language";
import { EditorSelection, type StateCommand } from "@codemirror/state";
import {
  findNext,
  findPrevious,
  gotoLine,
  openSearchPanel,
  selectNextOccurrence,
  selectSelectionMatches,
} from "@codemirror/search";
import type { KeyBinding } from "@codemirror/view";

const insertLineAbove: StateCommand = ({ state, dispatch }) => {
  if (state.readOnly) return false;
  const lines = new Map<number, string>();
  const positions = state.selection.ranges.map(({ head }) => {
    const line = state.doc.lineAt(head);
    lines.set(line.from, /^[\t ]*/.exec(line.text)?.[0] ?? "");
    return line.from;
  });
  const changes = state.changes(
    Array.from(lines, ([from, indent]) => ({ from, insert: `${indent}\n` })),
  );
  dispatch(
    state.update({
      changes,
      selection: EditorSelection.create(
        positions.map((from) =>
          EditorSelection.cursor(
            changes.mapPos(from, -1) + (lines.get(from)?.length ?? 0),
          ),
        ),
        state.selection.mainIndex,
      ),
      scrollIntoView: true,
      userEvent: "input",
    }),
  );
  return true;
};

export const vscodeEditorKeys: readonly KeyBinding[] = [
  { key: "Ctrl-g", run: gotoLine },
  {
    key: "Ctrl-h",
    mac: "Alt-Cmd-f",
    run(view) {
      const opened = openSearchPanel(view);
      view.dom
        .querySelector<HTMLInputElement>('.cm-search [name="replace"]')
        ?.focus();
      return opened;
    },
  },
  { key: "F3", mac: "Cmd-g", run: findNext },
  { key: "Shift-F3", mac: "Shift-Cmd-g", run: findPrevious },
  { key: "Alt-ArrowUp", run: moveLineUp },
  { key: "Alt-ArrowDown", run: moveLineDown },
  {
    key: "Shift-Alt-ArrowUp",
    linux: "Ctrl-Shift-Alt-ArrowUp",
    run: copyLineUp,
  },
  {
    key: "Shift-Alt-ArrowDown",
    linux: "Ctrl-Shift-Alt-ArrowDown",
    run: copyLineDown,
  },
  { key: "Mod-Shift-k", run: deleteLine },
  { key: "Mod-Enter", run: insertBlankLine },
  { key: "Mod-Shift-Enter", run: insertLineAbove, preventDefault: true },
  { key: "Mod-l", run: selectLine, preventDefault: true },
  { key: "Mod-u", run: undoSelection, preventDefault: true },
  { key: "Mod-/", run: toggleLineComment },
  { key: "Shift-Alt-a", linux: "Ctrl-Shift-a", run: toggleBlockComment },
  { key: "Mod-d", run: selectNextOccurrence, preventDefault: true },
  { key: "Mod-Shift-l", run: selectSelectionMatches },
  {
    key: "Shift-Alt-ArrowUp",
    mac: "Alt-Cmd-ArrowUp",
    win: "Ctrl-Alt-ArrowUp",
    run: addCursorAbove,
  },
  {
    key: "Shift-Alt-ArrowDown",
    mac: "Alt-Cmd-ArrowDown",
    win: "Ctrl-Alt-ArrowDown",
    run: addCursorBelow,
  },
  { key: "Mod-Shift-\\", run: cursorMatchingBracket },
  { key: "Mod-]", run: indentMore },
  { key: "Mod-[", run: indentLess },
  { key: "Ctrl-Shift-[", mac: "Alt-Cmd-[", run: foldCode },
  { key: "Ctrl-Shift-]", mac: "Alt-Cmd-]", run: unfoldCode },
];
