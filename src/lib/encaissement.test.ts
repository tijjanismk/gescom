// `node --test src/lib/encaissement.test.ts` — D71.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { commandeEncaissement, creancesDuClient } from "./encaissement.ts";

const avec = (...droits: string[]) => (p: string) => droits.includes(p);

test("chacun encaisse par la commande que son droit ouvre", () => {
  // Les droits livrés (noyau/src/amorcage.rs) : caissier et employé, puis comptable.
  assert.equal(commandeEncaissement(avec("ventes:creer", "paiements:creer", "pieces:creer")), "enregistrer_paiement");
  assert.equal(commandeEncaissement(avec("creances:gerer", "tiers:lire_solde")), "regler_creance");
  assert.equal(commandeEncaissement(avec("creances:gerer", "paiements:creer")), "regler_creance");
  assert.equal(commandeEncaissement(avec("ventes:creer")), null);
});

test("deux clients du même nom ne partagent pas leurs dettes", () => {
  const toutes = [
    { client_id: "a", client_nom: "Awa Traoré", reste: 5000 },
    { client_id: "b", client_nom: "Awa Traoré", reste: 9000 },
  ];
  assert.deepEqual(creancesDuClient(toutes, "a").map(c => c.reste), [5000]);
});

// Les écrans se servent bien de ces règles : la ligne fautive, remise en
// place, repasserait partout ailleurs.
test("les écrans suivent la règle, sans la recopier", () => {
  const lire = (f: string) => readFileSync(join(import.meta.dirname, "..", f), "utf8");
  const pieces = lire("pages/Pieces.tsx"), fiche = lire("pages/FicheClient.tsx"), achats = lire("pages/Achats.tsx");
  assert.match(pieces, /invoke\(commandeEncaissement\(peut\)/);
  assert.doesNotMatch(pieces, /invoke\("regler_creance"/);
  assert.match(fiche, /creancesDuClient\(/);
  assert.match(achats, /modePaiement: moyen,/);
});

// Dans la fenêtre Tauri, `window.confirm` rend une promesse : sans
// `await`, elle vaut toujours « oui » et le geste part avant la réponse.
// Un achat s'annulait ainsi d'un seul clic. `confirm` et `message`
// viennent de `@tauri-apps/plugin-dialog`, et `confirm` s'attend.
test("aucun écran n'appelle les boîtes du navigateur, ni confirm ou ask sans await", () => {
  const racine = join(import.meta.dirname, "..");
  const fautes: string[] = [];
  const lire = (dossier: string): void => {
    for (const nom of readdirSync(dossier)) {
      const f = join(dossier, nom);
      if (statSync(f).isDirectory()) { lire(f); continue; }
      if (!/\.tsx?$/.test(nom) || nom.endsWith(".test.ts")) continue;
      const texte = readFileSync(f, "utf8");
      const greffon = /import \{([^}]*)\} from "@tauri-apps\/plugin-dialog"/.exec(texte)?.[1] ?? "";
      if (/\bas\b/.test(greffon)) fautes.push(`${relative(racine, f)} — ${greffon.trim()} : sans alias`);
      texte.split("\n").forEach((ligne, i) => {
        if (/^\s*(\/\/|\*|\/\*)/.test(ligne)) return;
        const ici = `${relative(racine, f)}:${i + 1} — ${ligne.trim()}`;
        if (/\b(window|globalThis)\??\.(confirm|alert|prompt)\b/.test(ligne)) fautes.push(ici);
        const m = /(?<![.\w])(confirm|ask|alert|prompt)\(/.exec(ligne);
        if (!m || /function\s+$/.test(ligne.slice(0, m.index))) return;
        const attendu = /await\s+$/.test(ligne.slice(0, m.index));
        if (!attendu || !new RegExp(`\\b${m[1]}\\b`).test(greffon)) fautes.push(ici);
      });
    }
  };
  lire(racine);
  assert.deepEqual(fautes, [], `\n${fautes.join("\n")}`);
});
