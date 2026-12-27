import fs from "node:fs";

function fail(message) {
  throw new Error(`video extension sets out of sync: ${message}`);
}

function normalize(extensions) {
  return [...new Set(extensions.map((ext) => ext.toLowerCase().replace(/^\./, "")))].sort();
}

function expectSame(label, extensions, referenceLabel, reference) {
  const actual = normalize(extensions);
  if (actual.join(",") !== reference.join(",")) {
    fail(
      `${label} has [${actual.join(", ")}], but ${referenceLabel} has [${reference.join(", ")}]`
    );
  }
  return actual;
}

const config = JSON.parse(fs.readFileSync("native/tauri.conf.json", "utf8"));
const videoAssociation = (config.bundle?.fileAssociations ?? []).find(
  (association) => association.name === "Video"
);
if (
  !videoAssociation ||
  !Array.isArray(videoAssociation.ext) ||
  videoAssociation.ext.length === 0
) {
  fail("tauri.conf.json has no Video fileAssociations extension list to compare against");
}
const referenceLabel = "tauri.conf.json fileAssociations";
const reference = normalize(videoAssociation.ext);

const source = fs.readFileSync("native/src/media.rs", "utf8");
const extensions = source.match(/pub const VIDEO:.*?= \[([^\]]+)\]/s);
if (!extensions) fail("Missing native VIDEO extensions");
expectSame(
  "native file picker",
  [...extensions[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]),
  referenceLabel,
  reference
);
console.log("Desktop file associations match native imports");
