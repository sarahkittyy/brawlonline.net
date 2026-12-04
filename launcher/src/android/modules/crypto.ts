import { crypto } from "../node_shims";
export default crypto;
export const { createHash, randomUUID, randomBytes } = crypto;
