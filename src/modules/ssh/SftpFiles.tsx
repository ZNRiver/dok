// Added for Dok. Licensed under Apache-2.0.
import { ValidatedForm } from "@/components/ui/validated-form";
import { Button } from "@/components/ui/button";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { nativeDropClientPoint } from "@/lib/nativeDropPoint";
import { IS_WINDOWS } from "@/lib/platform";
import {
  Add01Icon,
  ArrowUp01Icon,
  Download01Icon,
  File01Icon,
  Folder01Icon,
  MoreHorizontalIcon,
  Refresh01Icon,
  Upload01Icon,
} from "@hugeicons/core-free-icons";
import { HugeiconsIcon } from "@hugeicons/react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { type DragDropEvent, getCurrentWebview } from "@tauri-apps/api/webview";
import {
  type FormEvent,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
} from "react";
import { receiveSshPrompt, type SshPromptEvent } from "./prompts";

type Profile = { id: string; name: string };
type RemotePath = number[];
type Entry = {
  path: RemotePath;
  name: string;
  kind: "file" | "directory" | "link" | "other";
  size: number | null;
};
type Directory = {
  path: RemotePath;
  displayPath: string;
  parent: RemotePath;
  entries: Entry[];
  truncated: boolean;
};
type TextFile = { text: string; revision: string };
type UploadProgress = {
  name: string;
  fileNumber: number;
  fileCount: number;
  bytesWritten: number;
  totalBytes: number;
  complete: boolean;
};
type DialogState =
  | { kind: "createDirectory" | "createFile" }
  | { kind: "rename" | "delete"; entry: Entry }
  | { kind: "edit"; entry: Entry; document: TextFile };

function connectionId(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) =>
    byte.toString(16).padStart(2, "0"),
  ).join("");
}

function closeConnection(session: string) {
  void invoke("sftp_close", { session }).catch(() => {});
}

function errorText(error: unknown): string {
  if (typeof error === "string") return error;
  return error instanceof Error ? error.message : "The SFTP operation failed.";
}

function fileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 ** 2) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
}

export function SftpFiles({
  profiles,
  preferredProfile,
}: {
  profiles: Profile[];
  preferredProfile?: string;
}) {
  const [selected, setSelected] = useState<string>();
  const [profile, setProfile] = useState<Profile | null>(null);
  const [directory, setDirectory] = useState<Directory | null>(null);
  const [address, setAddress] = useState("");
  const [busy, setBusy] = useState("");
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");
  const [dialog, setDialog] = useState<DialogState | null>(null);
  const [uploadProgress, setUploadProgress] = useState<UploadProgress | null>(null);
  const [dropActive, setDropActive] = useState(false);
  const panel = useRef<HTMLElement>(null);
  const session = useRef<string | null>(null);
  const working = useRef(false);
  const candidate =
    profiles.find(({ id }) => id === (selected ?? preferredProfile)) ??
    profiles[0];

  useEffect(
    () => () => {
      if (session.current) closeConnection(session.current);
      session.current = null;
    },
    [],
  );

  function disconnect() {
    const id = session.current;
    session.current = null;
    if (id) closeConnection(id);
    working.current = false;
    setBusy("");
    setDirectory(null);
    setDialog(null);
    setProfile(null);
    setError("");
    setNotice("");
    setDropActive(false);
    setUploadProgress(null);
  }

  function showDirectory(next: Directory) {
    setDirectory(next);
    setAddress(next.displayPath);
  }

  async function connect() {
    if (!candidate || session.current) return;
    const id = connectionId();
    session.current = id;
    setProfile(candidate);
    setBusy("Connecting…");
    setError("");
    const prompts = new Channel<SshPromptEvent>(receiveSshPrompt);
    try {
      const next = await invoke<Directory>("sftp_connect", {
        session: id,
        profileId: candidate.id,
        prompts,
      });
      if (session.current === id) showDirectory(next);
    } catch (cause) {
      if (session.current === id) {
        disconnect();
        setError(errorText(cause));
      }
    } finally {
      if (session.current === id) setBusy("");
    }
  }

  async function execute(
    message: string,
    action: (id: string) => Promise<void>,
  ) {
    const id = session.current;
    if (!id || working.current) return;
    working.current = true;
    setBusy(message);
    setError("");
    setNotice("");
    try {
      await action(id);
    } catch (cause) {
      if (session.current === id) setError(errorText(cause));
    } finally {
      if (session.current === id) {
        working.current = false;
        setBusy("");
      }
    }
  }

  async function navigate(id: string, path: RemotePath) {
    const next = await invoke<Directory>("sftp_list", { session: id, path });
    if (session.current === id) showDirectory(next);
  }

  function upload(destination: RemotePath, droppedFiles?: string[]) {
    void execute(droppedFiles ? "Uploading…" : "Choose a file…", async (id) => {
      const progress = new Channel<UploadProgress>((update) => {
        if (session.current === id) setUploadProgress(update);
      });
      let uploaded: boolean;
      try {
        uploaded = await invoke<boolean>("sftp_upload", {
          session: id,
          directory: destination,
          droppedFiles: droppedFiles ?? null,
          progress,
        });
      } catch (cause) {
        // A batch may have completed earlier files before encountering an error.
        if (droppedFiles && session.current === id) {
          await navigate(id, destination).catch(() => {});
        }
        throw cause;
      } finally {
        progress.onmessage = () => {};
        if (session.current === id) setUploadProgress(null);
      }
      if (uploaded && session.current === id) {
        setBusy("Refreshing…");
        setNotice("Upload complete.");
        await navigate(id, destination);
      }
    });
  }

  const handleFileDrop = useEffectEvent((event: DragDropEvent) => {
    if (event.type === "leave" || !directory || dialog || working.current) {
      setDropActive(false);
      return;
    }
    const { x, y } = nativeDropClientPoint(
      event.position,
      IS_WINDOWS,
      window.devicePixelRatio,
    );
    const overPanel =
      panel.current?.contains(document.elementFromPoint(x, y)) ?? false;
    setDropActive(event.type !== "drop" && overPanel);
    if (event.type === "drop" && overPanel && event.paths.length > 0) {
      upload(directory.path, event.paths);
    }
  });

  const connected = directory !== null;
  useEffect(() => {
    if (!connected) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void getCurrentWebview()
      .onDragDropEvent(({ payload }) => {
        if (!disposed) handleFileDrop(payload);
      })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch((cause) => console.error("[dok] SFTP drop listen failed:", cause));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [connected]);

  function openEntry(entry: Entry) {
    if (entry.kind === "directory" || entry.kind === "link") {
      void execute("Opening folder…", (id) => navigate(id, entry.path));
      return;
    }
    if (entry.kind === "file") {
      void execute("Opening file…", async (id) => {
        const document = await invoke<TextFile>("sftp_open_text", {
          session: id,
          path: entry.path,
        });
        if (session.current === id)
          setDialog({ kind: "edit", entry, document });
      });
    }
  }

  function download(entry: Entry) {
    void execute("Downloading…", async (id) => {
      const saved = await invoke<boolean>("sftp_download", {
        session: id,
        path: entry.path,
      });
      if (saved && session.current === id)
        setNotice(`Downloaded ${entry.name}.`);
    });
  }

  function openDialog(next: DialogState) {
    setError("");
    setDialog(next);
  }

  function saveDialog(event?: FormEvent<HTMLFormElement>) {
    event?.preventDefault();
    if (!dialog || !directory) return;
    const form = event ? new FormData(event.currentTarget) : null;
    const name = String(form?.get("name") ?? "");
    const text = String(form?.get("text") ?? "");
    void execute(
      dialog.kind === "delete" ? "Deleting…" : "Saving…",
      async (id) => {
        if (dialog.kind === "edit") {
          await invoke("sftp_save_text", {
            session: id,
            path: dialog.entry.path,
            revision: dialog.document.revision,
            text,
          });
        } else {
          const kind = dialog.kind;
          let change: object;
          if (kind === "rename")
            change = { kind, path: dialog.entry.path, name };
          else if (kind === "delete")
            change = { kind, path: dialog.entry.path };
          else change = { kind, directory: directory.path, name };
          await invoke("sftp_change", { session: id, change });
        }
        if (session.current !== id) return;
        setDialog(null);
        setNotice(dialog.kind === "delete" ? "Deleted." : "Saved.");
        await navigate(id, directory.path);
      },
    );
  }

  const disabled = Boolean(busy);
  const uploadPercent = uploadProgress?.complete
    ? 100
    : uploadProgress?.totalBytes
      ? Math.min(
          99,
          Math.floor((uploadProgress.bytesWritten / uploadProgress.totalBytes) * 100),
        )
      : 0;
  const title =
    dialog?.kind === "edit"
      ? `Edit ${dialog.entry.name}`
      : dialog?.kind === "rename"
        ? "Rename"
        : dialog?.kind === "createDirectory"
          ? "New folder"
          : "New file";

  return (
    <section
      ref={panel}
      aria-label="SFTP files"
      className="relative flex h-full min-h-0 flex-col text-xs"
    >
      {!directory && (
        <div className="grid gap-2 px-3 py-3">
          {profile ? (
            <div className="flex items-center justify-between gap-2">
              <span role="status" className="truncate">
                Connecting to {profile.name}…
              </span>
              <Button size="xs" variant="ghost" onClick={disconnect}>
                Cancel
              </Button>
            </div>
          ) : candidate ? (
            <>
              <Label htmlFor="sftp-profile" className="text-xs">
                SSH connection
              </Label>
              <Select value={candidate.id} onValueChange={setSelected}>
                <SelectTrigger id="sftp-profile" size="sm" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent position="popper">
                  {profiles.map(({ id, name }) => (
                    <SelectItem key={id} value={id}>
                      {name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <Button size="sm" onClick={() => void connect()}>
                Connect
              </Button>
            </>
          ) : (
            <p className="text-muted-foreground">
              Add a profile in Connections first.
            </p>
          )}
        </div>
      )}
      {directory && (
        <>
          <div className="flex items-center justify-between gap-1 px-2 pt-1">
            <span className="truncate font-medium" title={profile?.name}>
              {profile?.name}
            </span>
            <Button size="xs" variant="ghost" onClick={disconnect}>
              Disconnect
            </Button>
          </div>
          <ValidatedForm
            className="flex items-center gap-1 px-2 py-1.5"
            onSubmit={(event) => {
              event.preventDefault();
              const path =
                address === directory.displayPath
                  ? directory.path
                  : Array.from(new TextEncoder().encode(address));
              void execute("Opening folder…", (id) => navigate(id, path));
            }}
          >
            <Button
              type="button"
              size="icon-xs"
              variant="ghost"
              aria-label="Parent folder"
              title="Parent folder"
              disabled={disabled}
              onClick={() =>
                void execute("Opening folder…", (id) =>
                  navigate(id, directory.parent),
                )
              }
            >
              <HugeiconsIcon icon={ArrowUp01Icon} />
            </Button>
            <Input
              aria-label="Remote path"
              title={directory.displayPath}
              className="h-7 rounded-md px-2 font-mono text-xs"
              value={address}
              disabled={disabled}
              onChange={(event) => setAddress(event.currentTarget.value)}
              required
            />
            <Button
              type="button"
              size="icon-xs"
              variant="ghost"
              aria-label="Refresh"
              title="Refresh"
              disabled={disabled}
              onClick={() =>
                void execute("Refreshing…", (id) =>
                  navigate(id, directory.path),
                )
              }
            >
              <HugeiconsIcon icon={Refresh01Icon} />
            </Button>
          </ValidatedForm>
          <div className="flex items-center gap-1 border-b border-border/50 px-2 pb-1.5">
            <Button
              size="xs"
              variant="outline"
              disabled={disabled}
              onClick={() => upload(directory.path)}
            >
              <HugeiconsIcon icon={Upload01Icon} />
              Upload
            </Button>
            <DropdownMenu modal={false}>
              <DropdownMenuTrigger asChild>
                <Button size="xs" variant="ghost" disabled={disabled}>
                  <HugeiconsIcon icon={Add01Icon} />
                  New
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                <DropdownMenuItem
                  onSelect={() => openDialog({ kind: "createDirectory" })}
                >
                  New folder
                </DropdownMenuItem>
                <DropdownMenuItem
                  onSelect={() => openDialog({ kind: "createFile" })}
                >
                  New file
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        </>
      )}
      {!dialog && error && (
        <p role="alert" className="break-all px-3 py-2 text-destructive">
          {error}
        </p>
      )}
      {directory && uploadProgress && (
        <div className="grid gap-1.5 px-3 py-2">
          <div className="flex items-center gap-2 text-muted-foreground">
            <span className="min-w-0 flex-1 truncate" title={uploadProgress.name}>
              {uploadProgress.fileCount > 1 &&
                `${uploadProgress.fileNumber}/${uploadProgress.fileCount} · `}
              {uploadProgress.name}
            </span>
            <span className="shrink-0 tabular-nums">{uploadPercent}%</span>
          </div>
          <progress
            aria-label={`Uploading ${uploadProgress.name}`}
            className="h-1.5 w-full appearance-none overflow-hidden rounded-full bg-muted [&::-moz-progress-bar]:bg-primary [&::-webkit-progress-bar]:bg-muted [&::-webkit-progress-value]:bg-primary"
            max={100}
            value={uploadPercent}
          />
        </div>
      )}
      {directory && !uploadProgress && (busy || notice) && (
        <p role="status" className="px-3 py-1.5 text-muted-foreground">
          {busy || notice}
        </p>
      )}
      {directory && directory.truncated && (
        <p className="px-3 py-1 text-muted-foreground">
          Showing the first 10,000 entries.
        </p>
      )}
      {directory && directory.entries.length === 0 && (
        <p className="px-3 py-2 text-muted-foreground">This folder is empty.</p>
      )}
      {directory && directory.entries.length > 0 && (
        <ul
          className="min-h-0 flex-1 overflow-y-auto px-1 py-1"
          aria-label="Remote folder contents"
        >
          {directory.entries.map((entry) => (
            <li
              key={entry.path.join(",")}
              className="group flex items-center gap-0.5 rounded-md hover:bg-muted/50"
            >
              <button
                type="button"
                disabled={disabled || entry.kind === "other"}
                onClick={() => openEntry(entry)}
                title={entry.name}
                className="flex min-w-0 flex-1 items-center gap-1.5 rounded-md px-2 py-1 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
              >
                <HugeiconsIcon
                  icon={entry.kind === "directory" ? Folder01Icon : File01Icon}
                  size={14}
                  className="shrink-0 text-muted-foreground"
                />
                <span className="min-w-0 flex-1 truncate">{entry.name}</span>
                {entry.size !== null && (
                  <span className="shrink-0 text-[10px] tabular-nums text-muted-foreground">
                    {fileSize(entry.size)}
                  </span>
                )}
              </button>
              <DropdownMenu modal={false}>
                <DropdownMenuTrigger asChild>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={`Actions for ${entry.name}`}
                    disabled={disabled}
                  >
                    <HugeiconsIcon icon={MoreHorizontalIcon} />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  {entry.kind === "file" && (
                    <DropdownMenuItem onSelect={() => openEntry(entry)}>
                      Edit text
                    </DropdownMenuItem>
                  )}
                  {(entry.kind === "file" || entry.kind === "link") && (
                    <DropdownMenuItem onSelect={() => download(entry)}>
                      <HugeiconsIcon icon={Download01Icon} />
                      Download
                    </DropdownMenuItem>
                  )}
                  <DropdownMenuItem
                    onSelect={() => openDialog({ kind: "rename", entry })}
                  >
                    Rename
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    variant="destructive"
                    onSelect={() => openDialog({ kind: "delete", entry })}
                  >
                    Delete
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </li>
          ))}
        </ul>
      )}
      {dialog?.kind === "delete" && (
        <AlertDialog
          open
          onOpenChange={(open) => !open && !disabled && setDialog(null)}
        >
          <AlertDialogContent>
            <AlertDialogHeader>
              <AlertDialogTitle>Delete remote item?</AlertDialogTitle>
              <AlertDialogDescription className="break-all">
                Delete {dialog.entry.name} from the server. Folders must be
                empty.
              </AlertDialogDescription>
            </AlertDialogHeader>
            {error && (
              <p role="alert" className="break-all text-xs text-destructive">
                {error}
              </p>
            )}
            <AlertDialogFooter>
              <AlertDialogCancel disabled={disabled}>Cancel</AlertDialogCancel>
              <Button
                type="button"
                variant="destructive"
                disabled={disabled}
                onClick={() => saveDialog()}
              >
                {disabled ? busy : "Delete"}
              </Button>
            </AlertDialogFooter>
          </AlertDialogContent>
        </AlertDialog>
      )}
      {dialog && dialog.kind !== "delete" && (
        <Dialog
          open
          onOpenChange={(open) => !open && !disabled && setDialog(null)}
        >
          <DialogContent
            className={
              dialog.kind === "edit"
                ? "max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-3xl"
                : undefined
            }
            showCloseButton={!disabled}
          >
            <DialogHeader>
              <DialogTitle className="break-all">{title}</DialogTitle>
              <DialogDescription
                className="truncate"
                title={directory?.displayPath}
              >
                {directory?.displayPath}
              </DialogDescription>
            </DialogHeader>
            <ValidatedForm className="grid gap-4" onSubmit={saveDialog}>
              {dialog.kind === "edit" ? (
                <Textarea
                  name="text"
                  aria-label="Remote file contents"
                  defaultValue={dialog.document.text}
                  spellCheck={false}
                  className="max-h-[58dvh] min-h-56 resize-y overflow-auto font-mono text-xs"
                  maxLength={2 * 1024 * 1024}
                  disabled={disabled}
                />
              ) : (
                <div className="grid gap-1.5">
                  <Label htmlFor="sftp-item-name">Name</Label>
                  <Input
                    id="sftp-item-name"
                    name="name"
                    defaultValue={
                      dialog.kind === "rename" ? dialog.entry.name : ""
                    }
                    required
                    disabled={disabled}
                  />
                </div>
              )}
              {error && (
                <p role="alert" className="break-all text-xs text-destructive">
                  {error}
                </p>
              )}
              <DialogFooter>
                <Button
                  type="button"
                  variant="outline"
                  disabled={disabled}
                  onClick={() => setDialog(null)}
                >
                  Cancel
                </Button>
                <Button type="submit" disabled={disabled}>
                  {disabled ? busy : "Save"}
                </Button>
              </DialogFooter>
            </ValidatedForm>
          </DialogContent>
        </Dialog>
      )}
      {directory && dropActive && !disabled && !dialog && (
        <div className="pointer-events-none absolute inset-1 z-10 grid place-items-center rounded-md border border-dashed border-primary bg-background/90 p-3 text-center font-medium">
          Drop files to upload
        </div>
      )}
    </section>
  );
}
