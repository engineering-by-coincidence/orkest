// Path to the `ork` CLI binary. `install.sh` rewrites ORK_BIN to an absolute path
// in the installed copy because desktop applications start with a minimal PATH.

export const ORK_BIN = "ork";

export function orkCandidates(homeDir = "") {
  const list = [];
  const push = (candidate) => {
    if (typeof candidate === "string" && candidate && !list.includes(candidate)) {
      list.push(candidate);
    }
  };
  if (ORK_BIN.includes("/")) push(ORK_BIN);
  if (homeDir) push(`${homeDir.replace(/\/+$/u, "")}/.local/bin/ork`);
  push(ORK_BIN);
  push("ork");
  return list;
}
