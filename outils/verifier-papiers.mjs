// outils/verifier-papiers.mjs — aucun texte saisi ne devient du code
// dans un papier imprimé (lot 6 de la revue du 20/11/2026, D65).
//
//   npm run verifier:papiers
//   node outils/verifier-papiers.mjs --copie <dossier>   # garde les papiers, propres et piégés
//
// 1. Chaque générateur exporté par src/lib/generer*.ts a son exemple.
// 2. Chaque papier est fabriqué avec un piège dans TOUS les textes de ses
//    données et de son habillage : le piège doit ressortir en texte.
// 3. Aucun écran ne fabrique de papier chez lui : ils vivent dans src/lib.
// 4. Un papier s'imprime par SCRIPT_IMPRESSION (lib/impression.ts), qui
//    ferme sa fenêtre : un script à lui la laissait ouverte sur la caisse.
import { build } from "esbuild";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ici = path.dirname(fileURLToPath(import.meta.url));
const src = path.join(ici, "..", "src");
const copie = process.argv.includes("--copie") ? process.argv[process.argv.indexOf("--copie") + 1] : null;
const fautes = [];

// ---- Les papiers, hors de l'écran : rien n'est appelé, rien ne s'ouvre.
const tmp = mkdtempSync(path.join(tmpdir(), "gescom-papiers-"));
const sortie = path.join(tmp, "papiers.mjs");
await build({
  entryPoints: [path.join(ici, "papiers-exemples.ts")], outfile: sortie, bundle: true, format: "esm",
  platform: "node", logLevel: "error", loader: { ".md": "text" },
  plugins: [{
    name: "gescom",
    setup(b) {
      b.onResolve({ filter: /^@\/lib\/pont$/ }, () => ({ path: "pont", namespace: "vide" }));
      b.onLoad({ filter: /.*/, namespace: "vide" }, () => ({ contents: "export const appeler = async () => null; export const enReseau = () => false;" }));
      b.onResolve({ filter: /^@\// }, a => b.resolve("./" + a.path.slice(2), { resolveDir: src, kind: a.kind }));
      b.onResolve({ filter: /\.md\?raw$/ }, a => ({ path: path.resolve(a.resolveDir, a.path.replace("?raw", "")) }));
    },
  }],
});
const { EXEMPLES, MODULES, habillages, mention } = await import(pathToFileURL(sortie).href);
rmSync(tmp, { recursive: true, force: true });

// ---- 1. Pas de générateur oublié.
const testes = new Set(EXEMPLES.map(e => e.generateur));
for (const fichier of readdirSync(path.join(src, "lib")).filter(f => /^generer\w+\.ts$/.test(f))) {
  const module = MODULES[fichier.replace(".ts", "")];
  if (!module) { fautes.push(`${fichier} : absent de outils/papiers-exemples.ts`); continue; }
  for (const nom of Object.keys(module).filter(n => /^generer/.test(n))) {
    if (!testes.has(nom)) fautes.push(`${nom} (${fichier}) : aucun exemple dans outils/papiers-exemples.ts`);
  }
}

// ---- 2. Le piège, dans tous les textes sauf les choix fermés du code.
const PIEGE = `<img src=x onerror=piege()>" onpiege="1" ' onpiege='1' &<b>`;
const CHOIX = new Set(["type_piece", "tiers_type", "cote", "format", "sens", "colonnes", "coordonnees", "genre"]);
const pieger = (v, cle) =>
  typeof v === "string" ? (CHOIX.has(cle) ? v : v + PIEGE)
    : Array.isArray(v) ? v.map(x => pieger(x, cle))
      : v && typeof v === "object" ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, pieger(x, k)]))
        : v;
// Ce qui trahit un texte devenu code : une balise née du piège, ou un
// attribut né d'un guillemet non échappé.
const EVADE = /<img src=x|["'] onpiege=|&<b>/g;

let n = 0;
if (copie) mkdirSync(copie, { recursive: true });
for (const [i, e] of EXEMPLES.entries()) {
  for (const [nom, h] of Object.entries(e.nu ? { nu: {} } : habillages)) {
    n++;
    const titre = `${e.generateur} #${i} (${nom})`;
    const propre = e.faire(e.donnees, h);
    if (copie) writeFileSync(path.join(copie, `${i}-${e.generateur}-${nom}.html`), propre);
    const html = e.faire(pieger(e.donnees), pieger(h));
    if (copie) writeFileSync(path.join(copie, `${i}-${e.generateur}-${nom}-piege.html`), html);
    if (!/&lt;img src=x/.test(html) && !/CA|Creances|TVA/.test(e.generateur)) fautes.push(`${titre} : le piège n'est pas arrivé jusqu'au papier`);
    for (const m of [...html.matchAll(EVADE)].slice(0, 3)) {
      fautes.push(`${titre} : …${html.slice(Math.max(0, m.index - 70), m.index + 24).replace(/\s+/g, " ")}…`);
    }
  }
}

// La mention garde le gras et les retours à la ligne, rien d'autre.
const avecMention = m => mention({ reglage: { mention: m } }, "");
for (const [saisi, attendu] of [
  ["Payable à 30 jours. <b>Merci.</b>", "Payable à 30 jours. <b>Merci.</b>"],
  ["A<br>B<br/>C", "A<br>B<br>C"],
  ['<b onclick="x()">A</b>', "&lt;b onclick=&quot;x()&quot;&gt;A</b>"],
  ["<script>x()</script>", "&lt;script&gt;x()&lt;/script&gt;"],
  ["Awa & fils", "Awa &amp; fils"],
]) {
  if (avecMention(saisi) !== attendu) fautes.push(`mention « ${saisi} » : ${avecMention(saisi)}`);
}

// ---- 3. Pas de papier fabriqué dans un écran.
const fichiers = d => readdirSync(d, { withFileTypes: true }).flatMap(f =>
  f.isDirectory() ? fichiers(path.join(d, f.name)) : [path.join(d, f.name)]);
for (const f of fichiers(src).filter(f => /\.tsx?$/.test(f))) {
  const texte = readFileSync(f, "utf8");
  const court = path.relative(src, f).replaceAll("\\", "/");
  const papier = /^lib\/(generer\w+|impression|ean13)\.ts$/.test(court);
  if (!papier && /<!doctype html|`\s*<(html|table|tr|td|div)[\s>]/i.test(texte)) fautes.push(`${court} : un papier se fabrique dans src/lib/generer*.ts`);
  if (court !== "lib/impression.ts" && /(function|const) esc\b/.test(texte)) fautes.push(`${court} : une seule fonction esc, celle de lib/impression.ts`);
  if (/^lib\/generer\w+\.ts$/.test(court) && /<script/i.test(texte)) fautes.push(`${court} : le script d'impression est SCRIPT_IMPRESSION, dans lib/impression.ts`);
  if (/dangerouslySetInnerHTML|\.innerHTML\s*=/.test(texte)) fautes.push(`${court} : du HTML posé dans la page de l'application`);
}

if (fautes.length) {
  console.error(fautes.map(f => "✗ " + f).join("\n"));
  console.error(`\n${fautes.length} faute(s) sur ${n} papiers.`);
  process.exit(1);
}
console.log(`${n} papiers piégés, aucun texte n'est devenu du code.`);
