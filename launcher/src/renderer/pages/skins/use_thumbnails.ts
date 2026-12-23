import { useCallback, useEffect, useRef, useState } from "react";

/** The library's thumbnails, the game's own pictures of the skins: asked for as tiles show, each coming when made. */
export const useThumbnails = () => {
  const [thumbs, setThumbs] = useState<Record<string, string | null>>({});
  const asked = useRef(new Set<string>());

  useEffect(
    () =>
      window.launcher.skins.onThumbnail((sha256, url) => {
        setThumbs((was) => ({ ...was, [sha256]: url }));
      }),
    [],
  );

  const want = useCallback((shas: string[]) => {
    const fresh = shas.filter((s) => !asked.current.has(s));
    if (fresh.length === 0) {
      return;
    }
    fresh.forEach((s) => asked.current.add(s));
    void window.launcher.skins.thumbnails(fresh).then((made) => setThumbs((was) => ({ ...was, ...made })));
  }, []);

  return { thumbs, want };
};
