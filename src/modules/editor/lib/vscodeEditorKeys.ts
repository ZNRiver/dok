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
  moveLineDown,
  moveLineUp,
  toggleBlockComment,
  toggleLineComment,
} from "@codemirror/commands";
import { foldCode, unfoldCode } from "@codemirror/language";
import {
  findNext,
  findPrevious,
  gotoLine,
  openSearchPanel,
  selectNextOccurrence,
  selectSelectionMatches,
} from "@codemirror/search";
import type { KeyBinding } from "@codemirror/view";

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
