import { execFileSync } from "node:child_process";
import { copyFileSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

// Keep the locked bundler's architecture, registry, associations, installer
// hooks and uninstall sections. Register video formats for Open With only.
// Fail closed if a CLI upgrade changes the generated NSIS structure.
export function oneClick(dir, target) {
  const arch = target.startsWith("x86_64") ? "x64" : "arm64";
  const cwd = join(dir, "nsis", arch);
  let source = readFileSync(join(cwd, "installer.nsi"), "utf8").replace(/\r\n/g, "\n");
  function swap(start, end, replacement) {
    const i = source.indexOf(start);
    const j = source.indexOf(end, i + start.length);
    if (i < 0 || j < 0 || i !== source.lastIndexOf(start))
      throw new Error("Unexpected NSIS structure at " + start);
    source = source.slice(0, i) + replacement + "\n" + source.slice(j);
  }
  const version = JSON.parse(readFileSync("package.json", "utf8")).version;
  for (const line of [
    '!define INSTALLMODE "currentUser"',
    '!define OUTFILE "nsis-output.exe"',
    '!define VERSION "' + version + '"',
    '!define ARCH "' + arch + '"',
    '!define STARTMENUFOLDER ""',
  ]) {
    if (!source.includes(line)) throw new Error("Unexpected NSIS configuration, expected " + line);
  }
  swap(
    "; 1. Welcome Page",
    "; 4. Custom page",
    '!include "' + resolve("native/windows/one-click.nsh") + '"'
  );
  swap(
    "  ; Reinstalling the same version",
    "  \${If} $R0 = 0",
    `
  ; Keep the normal maintenance dialog for legacy MSI and downgrade cases.
  \${If} $WixMode != 1
  \${AndIf} $R0 != -1
    Abort
  \${EndIf}`
  );
  swap("; 5. Choose install directory", "; 6. Start menu shortcut", "");
  swap("; 8. Finish page", "; Uninstaller Pages", "");
  swap(
    "  ; Create desktop shortcut for silent",
    "  !ifmacrodef NSIS_HOOK_POSTINSTALL",
    `
  \${If} $DesktopWanted = 1
  \${OrIf} $PassiveMode = 1
  \${OrIf} \${Silent}
    Call CreateOrUpdateDesktopShortcut
  \${EndIf}
  SetAutoClose true`
  );
  swap("Section WebView2", "Section Install", "");
  swap("Function SkipIfPassive", "Function un.SkipIfPassive", "");
  const formats = JSON.parse(
    readFileSync("native/tauri.conf.json", "utf8")
  ).bundle.fileAssociations.find((a) => a.name === "Video").ext;
  for (const ext of formats) {
    for (const remove of [false, true]) {
      const prefix = "!insertmacro APP_" + (remove ? "UN" : "") + 'ASSOCIATE "' + ext + '" "Video"';
      const lines = source.split("\n").filter((line) => line.startsWith(prefix));
      if (lines.length !== 1) throw new Error("Unexpected Windows registration for " + ext);
      source = source.replace(
        lines[0],
        "!insertmacro Vidcord" + (remove ? "Remove" : "") + 'OpenWith "' + ext + '"'
      );
    }
  }
  if (/!insertmacro APP_(UN)?ASSOCIATE\b/.test(source))
    throw new Error("Unexpected default association");
  writeFileSync(join(cwd, "one-click.nsi"), source);
  const nsis = join(process.env.LOCALAPPDATA, "tauri", "NSIS");
  execFileSync(
    join(nsis, "makensis.exe"),
    ["/V2", "/INPUTCHARSET", "UTF8", "/DVIDCORD_ONE_CLICK", "one-click.nsi"],
    { cwd, stdio: "inherit", env: { ...process.env, NSISDIR: nsis } }
  );
  copyFileSync(
    join(cwd, "nsis-output.exe"),
    join(dir, "bundle", "nsis", `vidcord_${version}_${arch}-setup.exe`)
  );
}
