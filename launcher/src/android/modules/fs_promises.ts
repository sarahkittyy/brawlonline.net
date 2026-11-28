// fs/promises for the Android bundle: see fs.ts.
import { promises } from "./fs";

export { FileHandle } from "./fs";
export const {
  readFile,
  writeFile,
  appendFile,
  mkdir,
  rename,
  unlink,
  rm,
  rmdir,
  readdir,
  link,
  stat,
  lstat,
  chmod,
  mkdtemp,
  access,
  open,
} = promises;
export default promises;
