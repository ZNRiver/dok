// Added for Dok. Licensed under Apache-2.0.
import { ValidatedForm } from "@/components/ui/validated-form";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import {
  collectBrowserBackup,
  restoreBrowserBackup,
  type BrowserBackup,
} from "@/modules/settings/backupBrowser";
import { invoke } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { type FormEvent, useEffect, useState } from "react";
import { SectionHeader } from "../components/SectionHeader";

type Summary = {
  settings: number;
  themes: number;
  sshConnections: number;
  providerKeys: number;
  background: boolean;
};

type ImportState = { status: "locked" } | { status: "ready"; summary: Summary };

export function BackupSection() {
  const [encrypted, setEncrypted] = useState(true);
  const [file, setFile] = useState<ImportState | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const [restored, setRestored] = useState(false);

  useEffect(
    () => () => {
      void invoke("backup_cancel").catch(() => {});
    },
    [],
  );

  async function run(operation: () => Promise<void>) {
    setBusy(true);
    setError("");
    setMessage("");
    try {
      await operation();
    } catch (cause) {
      setError(
        typeof cause === "string"
          ? cause
          : cause instanceof Error
            ? cause.message
            : "The backup operation failed.",
      );
    } finally {
      setBusy(false);
    }
  }

  function exportBackup(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const values = new FormData(form);
    const password = encrypted ? String(values.get("password") ?? "") : null;
    if (encrypted && password !== values.get("confirmPassword")) {
      setError("The passwords do not match.");
      return;
    }
    void run(async () => {
      const browser = await collectBrowserBackup();
      if (await invoke<boolean>("backup_export", { password, browser })) {
        form.reset();
        setMessage("Backup exported.");
      }
    });
  }

  function unlock(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const password = new FormData(form).get("password");
    form.reset();
    void run(async () => {
      const summary = await invoke<Summary>("backup_unlock", { password });
      setFile({ status: "ready", summary });
    });
  }

  async function restore() {
    const browser = await invoke<BrowserBackup>("backup_browser_data");
    const rollback = await restoreBrowserBackup(browser);
    try {
      await invoke("backup_restore");
    } catch (cause) {
      await rollback();
      throw cause;
    }
    setFile(null);
    setRestored(true);
    setMessage(
      "Backup imported. Restart Dok to load the restored settings in every window.",
    );
  }

  const summary = file?.status === "ready" ? file.summary : null;

  return (
    <section className="flex flex-col gap-5" aria-label="Backup">
      <SectionHeader
        title="Backup"
        description="Save or restore your Dok settings in one file."
      />

      <ValidatedForm
        onSubmit={exportBackup}
        className="flex flex-col items-start gap-3 rounded-lg border border-border/60 bg-card/60 p-4"
      >
        <h2 className="text-sm font-medium">Export backup</h2>
        <div className="flex items-center gap-2">
          <Switch
            id="encrypt-backup"
            checked={encrypted}
            disabled={busy}
            onCheckedChange={setEncrypted}
          />
          <Label htmlFor="encrypt-backup">Encrypt with a password</Label>
        </div>
        <p className="text-xs text-muted-foreground">
          {encrypted
            ? "Includes saved SSH passwords, private keys, and AI provider keys."
            : "Exports preferences, themes and other settings. Enable encryption to include SSH connections and AI provider keys."}
        </p>
        {encrypted && (
          <div className="grid w-full gap-3 sm:grid-cols-2">
            <div className="grid gap-1.5">
              <Label htmlFor="backup-export-password">Password</Label>
              <Input
                id="backup-export-password"
                name="password"
                type="password"
                autoComplete="new-password"
                minLength={8}
                maxLength={1024}
                required
                disabled={busy}
              />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="backup-confirm-password">Confirm password</Label>
              <Input
                id="backup-confirm-password"
                name="confirmPassword"
                type="password"
                autoComplete="new-password"
                minLength={8}
                maxLength={1024}
                required
                disabled={busy}
              />
            </div>
          </div>
        )}
        <Button type="submit" size="sm" disabled={busy}>
          Export backup
        </Button>
      </ValidatedForm>

      <div className="flex flex-col items-start gap-3 rounded-lg border border-border/60 bg-card/60 p-4">
        <h2 className="text-sm font-medium">Import backup</h2>
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={busy}
          onClick={() =>
            void run(async () => {
              const next = await invoke<ImportState | null>("backup_choose");
              if (next) setFile(next);
            })
          }
        >
          Choose backup file
        </Button>
        {file?.status === "locked" && (
          <ValidatedForm
            onSubmit={unlock}
            className="grid w-full max-w-80 gap-2"
          >
            <Label htmlFor="backup-import-password">
              Password for this encrypted backup
            </Label>
            <Input
              id="backup-import-password"
              name="password"
              type="password"
              autoComplete="current-password"
              required
              maxLength={1024}
              disabled={busy}
            />
            <Button type="submit" size="sm" disabled={busy}>
              Unlock backup
            </Button>
          </ValidatedForm>
        )}
        {summary && (
          <>
            <p className="text-xs text-muted-foreground">
              {summary.settings} settings · {summary.themes} theme files ·{" "}
              {summary.sshConnections} SSH connections · {summary.providerKeys}{" "}
              provider keys{summary.background ? " · Background image" : ""}
            </p>
            <p className="text-xs text-muted-foreground">
              Settings in the backup replace their current values. SSH
              connections with the same ID are updated. Import files you trust
              since backups can change configured commands and provider
              endpoints.
            </p>
            <Button
              type="button"
              size="sm"
              disabled={busy}
              onClick={() => void run(restore)}
            >
              Import backup
            </Button>
          </>
        )}
        {file && (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            disabled={busy}
            onClick={() =>
              void run(async () => {
                await invoke("backup_cancel");
                setFile(null);
              })
            }
          >
            Cancel import
          </Button>
        )}
      </div>
      {busy && (
        <p role="status" className="text-xs text-muted-foreground">
          Working…
        </p>
      )}
      {message && (
        <p role="status" className="text-xs">
          {message}
        </p>
      )}
      {error && (
        <p role="alert" className="text-xs text-destructive">
          {error}
        </p>
      )}
      {restored && (
        <Button
          type="button"
          className="self-start"
          size="sm"
          disabled={busy}
          onClick={() => void run(relaunch)}
        >
          Restart Dok
        </Button>
      )}
    </section>
  );
}
