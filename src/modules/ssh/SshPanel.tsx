// Added for Dok. Licensed under Apache-2.0.
import { ValidatedForm } from "@/components/ui/validated-form";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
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
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import {
  Add01Icon,
  Delete02Icon,
  MoreHorizontalIcon,
  PencilEdit02Icon,
  ServerStack03Icon,
} from "@hugeicons/core-free-icons";
import { HugeiconsIcon } from "@hugeicons/react";
import { invoke } from "@tauri-apps/api/core";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { SftpFiles } from "./SftpFiles";

type Authentication = "password" | "privateKey";

type Profile = {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  authentication: Authentication;
};

type ProfileList =
  | { status: "loading" }
  | { status: "error"; message: string }
  | { status: "ready"; profiles: Profile[] };

const MAX_KEY_BYTES = 32 * 1024;
const authenticationLabels: Record<Authentication, string> = {
  password: "Password",
  privateKey: "Private key",
};

function errorMessage(error: unknown, fallback: string): string {
  if (typeof error === "string") return error;
  return error instanceof Error ? error.message : fallback;
}

export default function SshPanel({
  onConnect,
}: {
  onConnect: (profile: { id: string; name: string }) => void;
}) {
  const [list, setList] = useState<ProfileList>({ status: "loading" });
  const [section, setSection] = useState("connections");
  const [preferredProfile, setPreferredProfile] = useState<string>();
  const [draft, setDraft] = useState<"add" | Profile | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<Profile | null>(null);
  const saving = useRef(false);

  useEffect(() => {
    if (list.status !== "loading") return;
    let active = true;
    invoke<Profile[]>("ssh_profiles_list").then(
      (profiles) => {
        if (active) setList({ status: "ready", profiles });
      },
      (error: unknown) => {
        if (active) {
          setList({
            status: "error",
            message: errorMessage(error, "Could not load your connections."),
          });
        }
      },
    );
    return () => {
      active = false;
    };
  }, [list.status]);

  return (
    <section
      aria-label="SSH connections"
      className="flex h-full min-h-0 flex-col"
    >
      <Tabs
        value={section}
        onValueChange={setSection}
        className="h-full min-h-0 gap-0"
      >
        <div className="flex shrink-0 items-center justify-between gap-1 px-2 pt-1 pb-1.5">
          <TabsList variant="line" className="group-data-horizontal/tabs:h-7">
            <TabsTrigger value="connections" className="px-1.5 text-xs">
              Connections
            </TabsTrigger>
            <TabsTrigger value="files" className="px-1.5 text-xs">
              Files
            </TabsTrigger>
          </TabsList>
          {section === "connections" && (
            <Button
              size="xs"
              variant="ghost"
              aria-label="Add connection"
              disabled={list.status !== "ready"}
              onClick={() => setDraft("add")}
            >
              <HugeiconsIcon icon={Add01Icon} />
              Add
            </Button>
          )}
        </div>
        <TabsContent value="connections" className="flex min-h-0 flex-col">
          <Dialog
            open={draft !== null}
            onOpenChange={(next) => {
              if (!next && !saving.current) setDraft(null);
            }}
          >
            {draft && (
              <SshProfileForm
                profile={draft === "add" ? undefined : draft}
                saving={saving}
                onCancel={() => setDraft(null)}
                onSaved={(profile) => {
                  setList((current) => {
                    const profiles =
                      current.status === "ready" ? current.profiles : [];
                    return {
                      status: "ready",
                      profiles: [
                        ...profiles.filter((saved) => saved.id !== profile.id),
                        profile,
                      ].sort((a, b) => a.name.localeCompare(b.name)),
                    };
                  });
                  setDraft(null);
                }}
              />
            )}
          </Dialog>
          {deleteTarget && (
            <DeleteSshProfile
              profile={deleteTarget}
              onClose={() => setDeleteTarget(null)}
              onDeleted={(id) => {
                setList((current) =>
                  current.status === "ready"
                    ? {
                        status: "ready",
                        profiles: current.profiles.filter(
                          (profile) => profile.id !== id,
                        ),
                      }
                    : current,
                );
                setDeleteTarget(null);
              }}
            />
          )}
          {list.status === "loading" && (
            <p
              role="status"
              className="px-3 py-2 text-xs text-muted-foreground"
            >
              Loading connections…
            </p>
          )}
          {list.status === "error" && (
            <div className="space-y-2 px-3 py-2">
              <p role="alert" className="text-xs text-destructive">
                {list.message}
              </p>
              <Button
                size="xs"
                variant="outline"
                onClick={() => setList({ status: "loading" })}
              >
                Retry
              </Button>
            </div>
          )}
          {list.status === "ready" &&
            (list.profiles.length === 0 ? (
              <p className="px-3 py-2 text-xs text-muted-foreground">
                No saved connections.
              </p>
            ) : (
              <ul
                aria-label="Saved SSH connections"
                className="min-h-0 space-y-1 overflow-y-auto px-2 pb-2"
              >
                {list.profiles.map((profile) => {
                  const host = profile.host.includes(":")
                    ? `[${profile.host}]`
                    : profile.host;
                  const address = `${profile.username}@${host}:${profile.port}`;
                  return (
                    <li
                      key={profile.id}
                      className="flex items-center gap-0.5 rounded-md border border-border/50 bg-card/50 pr-0.5"
                    >
                      <button
                        type="button"
                        aria-label={`Connect to ${profile.name}`}
                        onClick={() => {
                          setPreferredProfile(profile.id);
                          onConnect(profile);
                        }}
                        className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-2 py-2 text-left outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring"
                      >
                        <HugeiconsIcon
                          icon={ServerStack03Icon}
                          size={16}
                          className="shrink-0 text-muted-foreground"
                        />
                        <span className="min-w-0 flex-1">
                          <span className="flex items-center justify-between gap-1">
                            <span
                              className="truncate text-xs font-medium"
                              title={profile.name}
                            >
                              {profile.name}
                            </span>
                            <span className="shrink-0 text-[10px] text-muted-foreground">
                              {authenticationLabels[profile.authentication]}
                            </span>
                          </span>
                          <span
                            className="block truncate font-mono text-[10px] text-muted-foreground"
                            title={address}
                          >
                            {address}
                          </span>
                        </span>
                      </button>
                      <DropdownMenu modal={false}>
                        <DropdownMenuTrigger asChild>
                          <Button
                            type="button"
                            size="icon-xs"
                            variant="ghost"
                            aria-label={`Manage ${profile.name}`}
                          >
                            <HugeiconsIcon icon={MoreHorizontalIcon} />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end">
                          <DropdownMenuItem onSelect={() => setDraft(profile)}>
                            <HugeiconsIcon icon={PencilEdit02Icon} />
                            Edit
                          </DropdownMenuItem>
                          <DropdownMenuItem
                            variant="destructive"
                            onSelect={() => setDeleteTarget(profile)}
                          >
                            <HugeiconsIcon icon={Delete02Icon} />
                            Delete
                          </DropdownMenuItem>
                        </DropdownMenuContent>
                      </DropdownMenu>
                    </li>
                  );
                })}
              </ul>
            ))}
        </TabsContent>
        <TabsContent
          value="files"
          forceMount
          className="flex min-h-0 flex-col data-[state=inactive]:hidden"
        >
          <SftpFiles
            profiles={list.status === "ready" ? list.profiles : []}
            preferredProfile={preferredProfile}
          />
        </TabsContent>
      </Tabs>
    </section>
  );
}

function SshProfileForm({
  profile,
  saving,
  onCancel,
  onSaved,
}: {
  profile?: Profile;
  saving: { current: boolean };
  onCancel: () => void;
  onSaved: (profile: Profile) => void;
}) {
  const [authentication, setAuthentication] = useState<Authentication>(
    profile?.authentication ?? "password",
  );
  const [pending, setPending] = useState(false);
  const [importing, setImporting] = useState(false);
  const [importedName, setImportedName] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const importedKey = useRef<string | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const needsCredential = !profile || profile.authentication !== authentication;

  async function importKey(file: File) {
    setError(null);
    if (file.size > MAX_KEY_BYTES) {
      setError("Choose a private key file up to 32 KB.");
      return;
    }
    setImporting(true);
    try {
      importedKey.current = await file.text();
      setImportedName(file.name);
    } catch {
      setError("Could not read that private key file.");
    } finally {
      setImporting(false);
    }
  }

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (saving.current || importing) return;
    const data = new FormData(event.currentTarget);
    saving.current = true;
    setPending(true);
    setError(null);
    try {
      const credential =
        authentication === "privateKey"
          ? (importedKey.current ?? data.get("credential"))
          : data.get("credential");
      const input = {
        name: data.get("name"),
        host: data.get("host"),
        port: Number(data.get("port")),
        username: data.get("username"),
        authentication,
        credential:
          !needsCredential && importedKey.current === null && credential === ""
            ? null
            : credential,
      };
      const saved = profile
        ? await invoke<Profile>("ssh_profile_update", { id: profile.id, input })
        : await invoke<Profile>("ssh_profile_add", { input });
      onSaved(saved);
    } catch (cause) {
      setError(errorMessage(cause, "Could not save this connection."));
    } finally {
      saving.current = false;
      setPending(false);
    }
  }

  return (
    <DialogContent
      className="max-h-[calc(100dvh-2rem)] gap-4 overflow-y-auto"
      showCloseButton={!pending}
    >
      <DialogHeader>
        <DialogTitle>
          {profile ? "Edit SSH connection" : "Add SSH connection"}
        </DialogTitle>
        <DialogDescription>
          {profile
            ? "Leave the credential blank to keep the saved one."
            : "Save the server details and the credential for this connection."}
        </DialogDescription>
      </DialogHeader>
      <ValidatedForm onSubmit={save} autoComplete="off" className="grid gap-4">
        <fieldset disabled={pending} className="grid gap-3.5">
          <div className="grid gap-1.5">
            <Label htmlFor="ssh-name">Name</Label>
            <Input
              id="ssh-name"
              name="name"
              defaultValue={profile?.name}
              required
              maxLength={80}
              placeholder="Production server"
            />
          </div>
          <div className="grid grid-cols-[1fr_5.5rem] gap-2">
            <div className="grid gap-1.5">
              <Label htmlFor="ssh-host">Host</Label>
              <Input
                id="ssh-host"
                name="host"
                defaultValue={profile?.host}
                required
                maxLength={254}
                placeholder="server.example.com"
                spellCheck={false}
              />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="ssh-port">Port</Label>
              <Input
                id="ssh-port"
                name="port"
                type="number"
                min={1}
                max={65535}
                defaultValue={profile?.port ?? 22}
                required
              />
            </div>
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="ssh-user">Username</Label>
            <Input
              id="ssh-user"
              name="username"
              defaultValue={profile?.username}
              required
              maxLength={64}
              spellCheck={false}
            />
          </div>
          <fieldset
            disabled={importing}
            className="grid grid-cols-2 gap-1 rounded-xl bg-muted/50 p-1"
          >
            <legend className="px-1 text-sm font-medium">Authentication</legend>
            {(["password", "privateKey"] as const).map((method) => (
              <label key={method} className="min-w-0">
                <input
                  type="radio"
                  name="authentication"
                  value={method}
                  checked={authentication === method}
                  onChange={() => {
                    setAuthentication(method);
                    setError(null);
                    importedKey.current = null;
                    setImportedName(null);
                  }}
                  className="peer sr-only"
                />
                <span className="block cursor-pointer rounded-lg py-1.5 text-center text-xs peer-checked:bg-card peer-checked:text-foreground peer-focus-visible:ring-2 peer-focus-visible:ring-ring">
                  {authenticationLabels[method]}
                </span>
              </label>
            ))}
          </fieldset>
          {authentication === "password" ? (
            <div key="password" className="grid gap-1.5">
              <Label htmlFor="ssh-password">Password</Label>
              <Input
                id="ssh-password"
                name="credential"
                type="password"
                autoComplete="new-password"
                required={needsCredential}
                maxLength={1024}
              />
            </div>
          ) : (
            <div key="key" className="grid gap-1.5">
              <div className="flex items-center justify-between gap-2">
                {importedName ? (
                  <span className="text-sm font-medium">Private key</span>
                ) : (
                  <Label htmlFor="ssh-key">Private key</Label>
                )}
                <Button
                  size="xs"
                  variant="outline"
                  type="button"
                  disabled={importing}
                  onClick={() => fileInput.current?.click()}
                >
                  {importing ? "Importing…" : "Import file"}
                </Button>
              </div>
              <input
                type="file"
                hidden
                ref={fileInput}
                onChange={(event) => {
                  const file = event.currentTarget.files?.[0];
                  event.currentTarget.value = "";
                  if (file) void importKey(file);
                }}
              />
              {importedName ? (
                <div className="flex items-center justify-between gap-2 rounded-md bg-muted/50 px-2 py-1.5">
                  <span
                    role="status"
                    className="truncate text-xs"
                    title={importedName}
                  >
                    {importedName}
                  </span>
                  <Button
                    size="xs"
                    variant="ghost"
                    type="button"
                    disabled={importing}
                    onClick={() => {
                      importedKey.current = null;
                      setImportedName(null);
                    }}
                  >
                    Paste instead
                  </Button>
                </div>
              ) : (
                <Textarea
                  id="ssh-key"
                  name="credential"
                  rows={4}
                  maxLength={MAX_KEY_BYTES}
                  className="max-h-36 font-mono text-xs"
                  placeholder="Paste your private key"
                  spellCheck={false}
                  readOnly={importing}
                  required={needsCredential}
                />
              )}
            </div>
          )}
        </fieldset>
        {error && (
          <p role="alert" className="text-xs text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            disabled={pending}
            onClick={onCancel}
          >
            Cancel
          </Button>
          <Button type="submit" disabled={pending || importing}>
            {pending ? "Saving…" : "Save connection"}
          </Button>
        </DialogFooter>
      </ValidatedForm>
    </DialogContent>
  );
}

function DeleteSshProfile({
  profile,
  onClose,
  onDeleted,
}: {
  profile: Profile;
  onClose: () => void;
  onDeleted: (id: string) => void;
}) {
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function confirmDelete() {
    if (deleting) return;
    setDeleting(true);
    setError(null);
    try {
      await invoke("ssh_profile_delete", { id: profile.id });
      onDeleted(profile.id);
    } catch (cause) {
      setError(errorMessage(cause, "Could not delete this connection."));
      setDeleting(false);
    }
  }

  return (
    <AlertDialog open onOpenChange={(open) => !open && !deleting && onClose()}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Delete SSH connection?</AlertDialogTitle>
          <AlertDialogDescription className="break-words">
            Delete {profile.name} and its saved credential.
          </AlertDialogDescription>
        </AlertDialogHeader>
        {error && (
          <p role="alert" className="text-xs text-destructive">
            {error}
          </p>
        )}
        <AlertDialogFooter>
          <AlertDialogCancel disabled={deleting}>Cancel</AlertDialogCancel>
          <Button
            type="button"
            variant="destructive"
            disabled={deleting}
            onClick={() => void confirmDelete()}
          >
            {deleting ? "Deleting…" : "Delete connection"}
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
