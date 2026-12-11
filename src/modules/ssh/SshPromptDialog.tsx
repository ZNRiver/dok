// Added for Dok. Licensed under Apache-2.0.
import { ValidatedForm } from "@/components/ui/validated-form";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { invoke } from "@tauri-apps/api/core";
import { useState, useSyncExternalStore, type FormEvent } from "react";
import {
  nextSshPrompt,
  receiveSshPrompt,
  subscribeSshPrompts,
  type SshPrompt,
} from "./prompts";

export function SshPromptDialog() {
  const prompt = useSyncExternalStore(subscribeSshPrompts, nextSshPrompt);
  return prompt ? <PromptDialog key={prompt.id} prompt={prompt} /> : null;
}

function PromptDialog({ prompt }: { prompt: SshPrompt }) {
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string>();
  const trust = prompt.kind === "trust";

  async function reply(answer: string | null) {
    if (sending) return;
    setSending(true);
    setError(undefined);
    try {
      await invoke("ssh_answer_prompt", { id: prompt.id, answer });
      receiveSshPrompt({ kind: "dismiss", id: prompt.id });
    } catch (cause) {
      setError(
        typeof cause === "string" ? cause : "Could not answer the SSH prompt.",
      );
      setSending(false);
    }
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const answer = trust
      ? "yes"
      : new FormData(event.currentTarget).get("passphrase");
    if (typeof answer === "string") void reply(answer);
  }

  return (
    <Dialog open onOpenChange={(open) => !open && void reply(null)}>
      <DialogContent showCloseButton={false}>
        <DialogHeader>
          <DialogTitle>
            {trust ? "Verify SSH server" : "Unlock private key"}
          </DialogTitle>
          <DialogDescription>
            {trust
              ? `Compare this fingerprint with the one supplied by the administrator of ${prompt.host}.`
              : `Enter the passphrase for the private key used to connect to ${prompt.host}.`}
          </DialogDescription>
        </DialogHeader>
        <ValidatedForm className="grid gap-4" onSubmit={submit}>
          {trust ? (
            <output className="select-text break-all rounded-lg bg-muted px-3 py-2 font-mono text-xs">
              {prompt.fingerprint}
            </output>
          ) : (
            <div className="grid gap-1.5">
              <Label htmlFor="ssh-unlock-passphrase">Passphrase</Label>
              <Input
                id="ssh-unlock-passphrase"
                name="passphrase"
                type="password"
                autoComplete="off"
                required
              />
            </div>
          )}
          {error && (
            <p role="alert" className="text-xs text-destructive">
              {error}
            </p>
          )}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={sending}
              onClick={() => void reply(null)}
            >
              Cancel
            </Button>
            <Button type="submit" disabled={sending}>
              {trust ? "Trust and connect" : "Connect"}
            </Button>
          </DialogFooter>
        </ValidatedForm>
      </DialogContent>
    </Dialog>
  );
}
