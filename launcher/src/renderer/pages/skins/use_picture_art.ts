import type { Library, LibrarySkin, PictureKind } from "@skins/types";
import { skinUsable } from "@skins/types";
import { useCallback, useEffect, useRef, useState } from "react";

import type { PictureEdit } from "./picture_menu";
import { SkinsPageMessages as Messages } from "./skins_page.messages";

/** The pictures a skin came without, of those the game can show it for. */
export const missingArt = (skin: LibrarySkin): PictureKind[] => {
  const has: Record<PictureKind, boolean> = {
    csp: skin.hasCsp,
    bp: skin.hasBp,
    stc: skin.hasStc,
  };
  return skinUsable(skin) ? (Object.keys(has) as PictureKind[]).filter((kind) => !has[kind]) : [];
};

type Making = Record<string, PictureKind[]>;

type Page = {
  onLibrary: (lib: Library) => void;
  /** A skin has other pictures now. */
  onChanged: (sha256: string) => void;
  /** A picture of a skin is being reset: what it had before shows at once. */
  onReset: (sha256: string, kind: PictureKind) => void;
  onError: (e: Error) => void;
};

/** The player's own pictures for their skins, uploaded or made of the skin. */
export const usePictureArt = (page: Page) => {
  const [making, setMaking] = useState<Making>({});
  /** The skins the game was asked for since it last had none to make, and whether each is done. */
  const [asked, setAsked] = useState<Record<string, boolean>>({});
  // (The page's handlers are new at each render, and the event is listened to once.)
  const latest = useRef(page);
  latest.current = page;

  /** The player's pictures of a skin change, and the page reads them again (also when they didn't: it showed so). */
  const changed = useCallback(async (sha256: string, library: Promise<Library>) => {
    try {
      latest.current.onLibrary(await library);
    } catch (e) {
      latest.current.onError(e as Error);
    }
    latest.current.onChanged(sha256);
  }, []);

  const busy = useCallback(
    (sha256: string, kinds: PictureKind[]) =>
      setMaking((was) => ({
        ...was,
        [sha256]: [...new Set([...(was[sha256] ?? []), ...kinds])],
      })),
    [],
  );
  const free = useCallback(
    (sha256: string, kinds: PictureKind[]) =>
      setMaking(({ [sha256]: of = [], ...rest }) => {
        const left = of.filter((kind) => !kinds.includes(kind));
        return left.length > 0 ? { ...rest, [sha256]: left } : rest;
      }),
    [],
  );
  /** The kinds the game makes of each skin (an upload is only waited for). */
  const inGame = useRef<Making>({});

  useEffect(
    () =>
      window.launcher.skins.onPicturesMade((sha256, made) => {
        const wanted = inGame.current[sha256];
        free(sha256, wanted ?? []);
        delete inGame.current[sha256];
        setAsked((was) => {
          const now = sha256 in was ? { ...was, [sha256]: true } : was;
          return Object.values(now).every(Boolean) ? {} : now;
        });
        if (made) {
          void changed(sha256, window.launcher.skins.library());
        } else if (wanted) {
          // (Not of one cancelled as it was being made.)
          latest.current.onError(new Error(Messages.somethingWentWrong()));
        }
      }),
    [changed, free],
  );

  const make = useCallback(
    (wanted: { sha256: string; kinds: PictureKind[] }[]) => {
      wanted.forEach(({ sha256, kinds }) => {
        inGame.current[sha256] = [...(inGame.current[sha256] ?? []), ...kinds];
        busy(sha256, kinds);
      });
      setAsked((was) => ({
        ...was,
        ...Object.fromEntries(wanted.map(({ sha256 }) => [sha256, false])),
      }));
      window.launcher.skins.makePictures(wanted).catch((e: Error) => {
        wanted.forEach(({ sha256, kinds }) => free(sha256, kinds));
        setAsked((was) => {
          const left = Object.entries(was).filter(([sha256]) => !wanted.some((w) => w.sha256 === sha256));
          return left.every(([, done]) => done) ? {} : Object.fromEntries(left);
        });
        latest.current.onError(e);
      });
    },
    [busy, free],
  );

  /** Stops the game making these; the rest it was asked for are still made. */
  const cancel = useCallback(
    (unwanted: { sha256: string; kinds: PictureKind[] }[]) => {
      const gone = new Set<string>();
      unwanted.forEach(({ sha256, kinds }) => {
        const left = (inGame.current[sha256] ?? []).filter((kind) => !kinds.includes(kind));
        if (left.length > 0) {
          inGame.current[sha256] = left;
        } else {
          delete inGame.current[sha256];
          gone.add(sha256);
        }
        free(sha256, kinds);
      });
      setAsked((was) => {
        const left = Object.entries(was).filter(([sha256, done]) => done || !gone.has(sha256));
        return left.every(([, done]) => done) ? {} : Object.fromEntries(left);
      });
      window.launcher.skins.cancelPictures(unwanted).catch((e: Error) => latest.current.onError(e));
    },
    [free],
  );
  /** Stops all the game is making. */
  const cancelAll = useCallback(
    () => cancel(Object.entries(inGame.current).map(([sha256, kinds]) => ({ sha256, kinds }))),
    [cancel],
  );

  const edit = useCallback(
    (skin: LibrarySkin): PictureEdit => {
      const { sha256 } = skin;
      const { setPicture, resetPicture } = window.launcher.skins;
      return {
        making: making[sha256] ?? [],
        // (An upload is only waited for. `making` changes with it.)
        cancellable: (making[sha256] ?? []).filter((kind) => inGame.current[sha256]?.includes(kind)),
        onCancel: (kinds) => cancel([{ sha256, kinds }]),
        onUpload: (kind, file) => {
          busy(sha256, [kind]);
          const path = window.launcher.utils.getFilePath(file);
          void changed(sha256, setPicture(sha256, kind, path)).then(() => free(sha256, [kind]));
        },
        onMake: skinUsable(skin) ? (kinds) => make([{ sha256, kinds }]) : undefined,
        onReset: (kind) => {
          latest.current.onReset(sha256, kind);
          void changed(sha256, resetPicture(sha256, kind));
        },
      };
    },
    [making, make, cancel, changed, busy, free],
  );

  /** Makes what these skins came without. */
  const makeMissing = useCallback(
    (skins: LibrarySkin[]) =>
      make(skins.map((s) => ({ sha256: s.sha256, kinds: missingArt(s) })).filter((w) => w.kinds.length > 0)),
    [make],
  );

  const all = Object.values(asked);
  /** How far the game is with the skins it makes pictures of (0 to 1), while it makes any. */
  const progress = all.length > 0 ? all.filter(Boolean).length / all.length : undefined;

  return { making, progress, edit, makeMissing, cancelAll };
};

export type PictureArt = ReturnType<typeof usePictureArt>;
