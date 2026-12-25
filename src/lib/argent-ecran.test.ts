// Le garde-fou des montants : `node --test src/lib/argent-ecran.test.ts`
//
// « 15.000 » tapé dans un champ `type="number"` vaut 15 (E5, H5). Un
// montant se tape dans `MoneyInput` et se lit par `parseMontant` ou
// `lireMontant`. Ce test relit les écrans et nomme chaque ligne qui
// revient en arrière.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const RACINE = join(import.meta.dirname, "..");
const ARGENT = /prix|montant|acompte|remboursement|fond\b/i;

function fichiers(dossier: string): string[] {
  return readdirSync(dossier).flatMap(nom => {
    const chemin = join(dossier, nom);
    if (statSync(chemin).isDirectory()) return fichiers(chemin);
    return nom.endsWith(".tsx") ? [chemin] : [];
  });
}

test("aucun montant lu par parseInt, parseFloat ou Number, ni tapé dans type=number", () => {
  const fautes: string[] = [];
  for (const f of fichiers(RACINE)) {
    const texte = readFileSync(f, "utf8");
    const dire = (i: number, quoi: string) =>
      fautes.push(`${relative(RACINE, f)}:${texte.slice(0, i).split("\n").length} — ${quoi}`);
    for (const m of texte.matchAll(/(?:parseInt|parseFloat|\bNumber)\(((?:[^()]|\([^()]*\))*)\)/g)) {
      const ligne = texte.slice(texte.lastIndexOf("\n", m.index) + 1, m.index);
      if (ARGENT.test(m[1]) || /"(prix\w*|montant\w*)", $/.test(ligne)) dire(m.index, `${m[0]} : parseMontant`);
    }
    // Une balise <Input …> ou <input …>, ses fonctions fléchées comprises.
    for (const m of texte.matchAll(/<[Ii]nput\b(?:=>|[^>])*>/g)) {
      const valeur = /\bvalue=\{([^}]*)\}/.exec(m[0])?.[1] ?? "";
      if (/type="number"|inputMode="numeric"/.test(m[0]) && ARGENT.test(valeur)) dire(m.index, `champ « ${valeur} » : MoneyInput`);
    }
  }
  fautes.splice(0, fautes.length, ...fautes.filter(f => !f.startsWith(join("components", "MoneyInput.tsx"))));
  assert.deepEqual(fautes, [], `\n${fautes.join("\n")}`);
});
