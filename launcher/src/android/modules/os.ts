// os for the Android bundle: the app's folders and the phone's basics.
function paths(): Record<string, string> {
  return JSON.parse(window.AndroidLauncherBridge!.sendSync("android:paths", "null") || "{}");
}
export const tmpdir = () => paths().cache;
export const homedir = () => paths().data;
export const platform = () => "android";
export const arch = () => "arm64";
export const type = () => "Linux";
export const release = () => "";
export const hostname = () => "android";
export const EOL = "\n";
export const cpus = () => [] as unknown[];
export const totalmem = () => 0;
export const freemem = () => 0;
export default { tmpdir, homedir, platform, arch, type, release, hostname, EOL, cpus, totalmem, freemem };
