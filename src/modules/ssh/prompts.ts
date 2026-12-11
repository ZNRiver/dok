// Added for Dok. Licensed under Apache-2.0.
export type SshPrompt =
  | { kind: "trust"; id: string; host: string; fingerprint: string }
  | { kind: "passphrase"; id: string; host: string };

export type SshPromptEvent = SshPrompt | { kind: "dismiss"; id: string };

let prompts: SshPrompt[] = [];
const listeners = new Set<() => void>();

export function receiveSshPrompt(event: SshPromptEvent) {
  prompts =
    event.kind === "dismiss"
      ? prompts.filter((prompt) => prompt.id !== event.id)
      : [...prompts, event];
  for (const notify of listeners) notify();
}

export function subscribeSshPrompts(notify: () => void) {
  listeners.add(notify);
  return () => {
    listeners.delete(notify);
  };
}

export function nextSshPrompt() {
  return prompts[0] ?? null;
}
