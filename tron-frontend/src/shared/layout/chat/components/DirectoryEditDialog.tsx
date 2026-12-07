import { FolderOpen } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { useToast } from "@/components/ui/toast";
import { updateDirectory, type DirectoryRecord } from "@/domain/directory/api/directoryApi";
import { chooseSystemDirectoryPath } from "@/domain/directory/api/systemDirectoryPicker";

interface DirectoryEditDialogProps {
  directory: DirectoryRecord;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

export function DirectoryEditDialog({ directory, open, onOpenChange }: DirectoryEditDialogProps) {
  const { t } = useTranslation("shell");
  const toast = useToast();
  const [name, setName] = useState(directory.name);
  const [path, setPath] = useState(directory.path);
  const [pending, setPending] = useState(false);
  const [picking, setPicking] = useState(false);
  const pickingRef = useRef(false);

  useEffect(() => {
    if (open) {
      setName(directory.name);
      setPath(directory.path);
    }
  }, [open, directory.name, directory.path]);

  async function chooseDirectory() {
    if (pickingRef.current || pending) return;
    pickingRef.current = true;
    setPicking(true);
    try {
      const selected = await chooseSystemDirectoryPath(directory.workspaceCode);
      if (!selected) return;
      setPath(selected);
    } catch (reason) {
      toast.error(reason instanceof Error ? reason.message : t("chatSidebar.directory.browseFailed"));
    } finally {
      pickingRef.current = false;
      setPicking(false);
    }
  }

  async function save() {
    const trimmedName = name.trim();
    const trimmedPath = path.trim();
    if (!trimmedName || !trimmedPath || pending || picking) return;
    if (trimmedName === directory.name && trimmedPath === directory.path) {
      onOpenChange(false);
      return;
    }
    setPending(true);
    try {
      await updateDirectory(directory.directoryCode, {
        name: trimmedName,
        ...(trimmedPath !== directory.path ? { path: trimmedPath } : {}),
      });
      onOpenChange(false);
      window.dispatchEvent(new Event("tron:directories-changed"));
    } catch (reason) {
      toast.error(reason instanceof Error ? reason.message : t("chatSidebar.directory.saveFailed"));
    } finally {
      setPending(false);
    }
  }

  const busy = pending || picking;

  return (
    <Dialog open={open} onOpenChange={(nextOpen) => { if (!nextOpen && !busy) onOpenChange(false); }}>
      <DialogContent className="sm:max-w-xl" showCloseButton={!busy}>
        <DialogHeader>
          <DialogTitle>{t("chatSidebar.directory.editTitle")}</DialogTitle>
        </DialogHeader>
        <fieldset disabled={busy} className="min-w-0 space-y-4">
          <Field>
            <FieldLabel className="gap-1" htmlFor={`directory-name-${directory.directoryCode}`}>
              {t("chatSidebar.directory.name")}
              <span className="text-destructive-foreground" aria-hidden="true">*</span>
            </FieldLabel>
            <Input
              id={`directory-name-${directory.directoryCode}`}
              required
              placeholder={t("chatSidebar.directory.namePlaceholder")}
              value={name}
              onChange={(event) => setName(event.target.value)}
            />
          </Field>
          <Field>
            <FieldLabel className="gap-1" htmlFor={`directory-path-${directory.directoryCode}`}>
              {t("chatSidebar.directory.path")}
              <span className="text-destructive-foreground" aria-hidden="true">*</span>
            </FieldLabel>
            <div className="flex w-full items-center gap-2">
              <Input
                id={`directory-path-${directory.directoryCode}`}
                required
                className="min-w-0 flex-1 font-mono"
                placeholder={t("chatSidebar.directory.pathPlaceholder")}
                value={path}
                onChange={(event) => setPath(event.target.value)}
              />
              <Button type="button" variant="outline" className="shrink-0" disabled={busy} onClick={() => void chooseDirectory()}>
                <FolderOpen size={16} aria-hidden="true" />
                {t("chatSidebar.directory.chooseFolder")}
              </Button>
            </div>
          </Field>
        </fieldset>
        <DialogFooter>
          <Button variant="outline" disabled={busy} onClick={() => onOpenChange(false)}>
            {t("chatSidebar.directory.cancel")}
          </Button>
          <Button disabled={!name.trim() || !path.trim() || busy} onClick={() => void save()}>
            {t("chatSidebar.directory.save")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
