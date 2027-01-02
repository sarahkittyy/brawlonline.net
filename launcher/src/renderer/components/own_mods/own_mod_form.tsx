import type { OwnMod, OwnModEdit } from "@accounts/types";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import IconButton from "@mui/material/IconButton";
import TextField from "@mui/material/TextField";
import { useState } from "react";

import { TickBox } from "@/components/tick_box/tick_box";
import { useIconBaseUrl } from "@/lib/icons";
import { FighterPicker } from "@/pages/skins/fighter";
import { errorText, refusalText } from "@/pages/skins/refusal";

import { OwnModsMessages as Messages } from "./own_mods.messages";
import styles from "./own_mods.module.css";
import { saveOwnMod, uploadOwnFile, useOwnMods } from "./own_mods_store";

/** What the server takes (accounts' own_mods.rs). */
const MAX = { name: 100, author: 100, link: 300, text: 10_000, pictures: 12 };
const MOD_FILES = ["zip", "rar", "7z", "pac", "pcs"];
const PICTURE_FILES = ["png", "jpg", "jpeg", "webp", "gif"];

const EMPTY = {
  name: "",
  author: "",
  authorPage: "",
  description: "",
  credits: "",
  fighter: null as number | null,
  nsfw: false,
  hidden: false,
  unverified: false,
  pictures: [] as string[],
};
type Draft = typeof EMPTY;

const draftOf = (mod: OwnMod | null): Draft =>
  mod ? (Object.fromEntries(Object.keys(EMPTY).map((k) => [k, mod[k as keyof Draft]])) as Draft) : EMPTY;

/** The mod's file: what the check found in it, and where on this machine it is, until it is on the server. */
type File = { path: string | null; name: string; costumes: number; online: number; offline: number };
const fileOf = (mod: OwnMod | null): File | null =>
  mod && { path: null, name: mod.fileName, costumes: mod.costumes, online: mod.online, offline: mod.offline };

/** The form of a mod on our own server, over whatever asked for it (`useOwnMods` `form`). */
export const OwnModForm = () => {
  const form = useOwnMods((s) => s.form);
  return form && <Form key={form.mod?.id ?? "new"} mod={form.mod} />;
};

const close = () => useOwnMods.setState({ form: null });

const Form = ({ mod }: { mod: OwnMod | null }) => {
  const [draft, setDraft] = useState(() => draftOf(mod));
  const [file, setFile] = useState(() => fileOf(mod));
  const [busy, setBusy] = useState<"file" | "pictures" | "save" | null>(null);
  const [error, setError] = useState("");
  const base = useIconBaseUrl();
  const change = (next: Partial<Draft>) => setDraft((was) => ({ ...was, ...next }));

  const run = (what: NonNullable<typeof busy>, job: () => Promise<void>) => {
    setBusy(what);
    setError("");
    job()
      .catch((e: Error) => setError(errorText(e)))
      .finally(() => setBusy(null));
  };
  const pick = async (extensions: string[], properties: "openFile"[] | ("openFile" | "multiSelections")[]) => {
    const picked = await window.launcher.common.showOpenDialog({
      properties,
      filters: [{ name: extensions.map((e) => `.${e}`).join(" "), extensions }],
    });
    return picked.canceled ? [] : picked.filePaths;
  };
  /** Checked as an install of it would be, before anything of it goes to the server. */
  const pickFile = async () => {
    const [path] = await pick(MOD_FILES, ["openFile"]);
    if (!path) {
      return;
    }
    const checked = await window.launcher.skins.checkFile(path);
    if (checked.online + checked.offline === 0) {
      throw new Error(refusalText(checked.result));
    }
    const { name, costumes, online, offline } = checked;
    setFile({ path, name, costumes, online, offline });
    setDraft((was) => ({
      ...was,
      fighter: checked.fighter ?? was.fighter,
      name: was.name || name.replace(/\.[^.]+$/, "").replace(/_+/g, " "),
    }));
  };
  const pickPictures = async () => {
    const room = MAX.pictures - draft.pictures.length;
    for (const path of (await pick(PICTURE_FILES, ["openFile", "multiSelections"])).slice(0, room)) {
      const { name } = await uploadOwnFile(path);
      setDraft((was) => ({ ...was, pictures: [...was.pictures.filter((p) => p !== name), name] }));
    }
  };
  const save = async () => {
    const { fighter, ...rest } = draft;
    if (!file || fighter === null) {
      return;
    }
    const edit: OwnModEdit = { ...rest, fighter };
    if (file.path !== null) {
      const { name, costumes, online, offline } = file;
      edit.file = { stored: (await uploadOwnFile(file.path)).name, name, costumes, online, offline };
    }
    await saveOwnMod(mod?.id ?? null, edit);
    close();
  };

  const text = (key: "name" | "author" | "authorPage" | "description" | "credits", max: number, lines = 1) => (
    <TextField
      label={Messages[key]()}
      size="small"
      fullWidth={true}
      value={draft[key]}
      multiline={lines > 1}
      minRows={lines > 1 ? lines : undefined}
      maxRows={lines > 1 ? 10 : undefined}
      placeholder={key === "credits" ? Messages.creditsHint() : key === "authorPage" ? "https://" : undefined}
      inputProps={{ maxLength: max, "data-testid": `own-mod-form-${key}` }}
      onChange={(e) => change({ [key]: e.target.value })}
    />
  );
  const mark = (key: "nsfw" | "hidden" | "unverified", label: string, ticked: boolean) => (
    <button
      type="button"
      role="checkbox"
      aria-checked={ticked}
      className={styles.mark}
      onClick={() => change({ [key]: !draft[key] })}
    >
      <TickBox ticked={ticked} />
      {label}
    </button>
  );
  const unusable = file ? file.costumes - file.online - file.offline : 0;
  return (
    <Dialog open={true} onClose={() => busy === null && close()} maxWidth="sm" fullWidth={true}>
      <DialogTitle>{mod ? Messages.editTitle() : Messages.add()}</DialogTitle>
      <DialogContent>
        <div className={styles.fields} data-testid="own-mod-form">
          <div className={styles.row}>
            <Button
              variant="outlined"
              startIcon={busy === "file" ? <CircularProgress size={16} /> : <UploadFileOutlinedIcon />}
              disabled={busy !== null}
              onClick={() => run("file", pickFile)}
              data-testid="own-mod-form-file"
            >
              {Messages.file()}
            </Button>
            {file && (
              <>
                <span className={styles.fileName}>{file.name}</span>
                <span className={styles.found} data-testid="own-mod-form-found">
                  {[
                    Messages.costumes(file.costumes),
                    file.offline > 0 && Messages.offline(file.offline),
                    unusable > 0 && Messages.unusable(unusable),
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
                <FighterPicker value={draft.fighter} onChange={(fighter) => change({ fighter })} />
              </>
            )}
          </div>
          {text("name", MAX.name)}
          <div className={styles.pair}>
            {text("author", MAX.author)}
            {text("authorPage", MAX.link)}
          </div>
          {text("description", MAX.text, 3)}
          {text("credits", MAX.text, 2)}
          <div className={styles.row}>
            {draft.pictures.map((name) => (
              <span key={name} className={styles.picture} data-testid="own-mod-form-picture">
                <img src={`${base}/v1/mods/pictures/${name}`} alt="" draggable={false} />
                <IconButton
                  size="small"
                  aria-label={Messages.remove()}
                  onClick={() => change({ pictures: draft.pictures.filter((p) => p !== name) })}
                >
                  <CloseRoundedIcon fontSize="inherit" />
                </IconButton>
              </span>
            ))}
            <Button
              variant="outlined"
              startIcon={busy === "pictures" ? <CircularProgress size={16} /> : <UploadFileOutlinedIcon />}
              disabled={busy !== null || draft.pictures.length >= MAX.pictures}
              onClick={() => run("pictures", pickPictures)}
              data-testid="own-mod-form-pictures"
            >
              {Messages.pictures()}
            </Button>
          </div>
          <div className={styles.marks}>
            {mark("unverified", Messages.verified(), !draft.unverified)}
            {mark("nsfw", Messages.mature(), draft.nsfw)}
            {mark("hidden", Messages.hidden(), draft.hidden)}
          </div>
        </div>
        {error && <p className={styles.error}>{error}</p>}
      </DialogContent>
      <DialogActions>
        <Button color="secondary" disabled={busy === "save"} onClick={close}>
          {Messages.cancel()}
        </Button>
        <Button
          variant="contained"
          startIcon={busy === "save" && <CircularProgress size={16} />}
          disabled={busy !== null || !file || draft.fighter === null || draft.name.trim() === ""}
          onClick={() => run("save", save)}
          data-testid="own-mod-form-save"
        >
          {Messages.save()}
        </Button>
      </DialogActions>
    </Dialog>
  );
};
