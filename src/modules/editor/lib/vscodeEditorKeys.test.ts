// Added for Dok. Licensed under Apache-2.0.
import {
  EditorSelection,
  EditorState,
  type Transaction,
} from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { expect, it } from "vitest";
import { vscodeEditorKeys } from "./vscodeEditorKeys";

it("inserts one indented line above each cursor line", () => {
  let state = EditorState.create({
    doc: "  first\n\tsecond",
    selection: EditorSelection.create(
      [
        EditorSelection.cursor(3),
        EditorSelection.cursor(5),
        EditorSelection.cursor(11),
      ],
      2,
    ),
    extensions: [EditorState.allowMultipleSelections.of(true)],
  });
  const command = vscodeEditorKeys.find(
    ({ key }) => key === "Mod-Shift-Enter",
  )?.run;
  expect(
    command?.({
      state,
      dispatch: (tr: Transaction) => {
        state = tr.state;
      },
    } as EditorView),
  ).toBe(true);
  expect(state.doc.toString()).toBe("  \n  first\n\t\n\tsecond");
  expect(state.selection.ranges.map(({ head }) => head)).toEqual([2, 12]);
  expect(state.selection.main.head).toBe(12);
});
