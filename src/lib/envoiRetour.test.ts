// `node --test src/lib/envoiRetour.test.ts` — un retour ne part qu'une fois (D71).
import { test } from "node:test";
import assert from "node:assert/strict";
import { cleDuRetour, type EnvoiRetour, envoyerRetour, retourEnAttente } from "./envoiRetour.ts";
import { REPONSE_COUPEE, serveurInjoignable } from "./reponse.ts";

const geste = (venteId: string): EnvoiRetour => ({
  cle: "k1", venteId, session: "d|awa", mode: "remboursement",
  params: { articles: [{ ligne_vente_id: "l", quantite: 1 }] },
  rendu: [{ article_nom: "Sucre", unite_libelle: "sac", quantite: 1 }], remis: [],
});
const ok = { montant_credit: 800, part_creance: 0, part_client: 800, part_especes: 800, part_avoir: 0, reliquat: 0, numero_avoir: null };
const refuse = (raison: string) => async () => { throw raison; };

test("sans réponse, le geste reste : rouvrir la vente renvoie la même clé", async () => {
  for (const perte of [REPONSE_COUPEE, serveurInjoignable("10.0.0.1:40000")]) {
    assert.equal((await envoyerRetour(geste("v1"), refuse(perte))).etat, "inconnue");
    const g = retourEnAttente("d|awa", "v1");
    assert.equal(g?.cle, "k1");
    assert.equal(retourEnAttente("d|awa", "v2"), null, "une autre vente n'est pas figée");
    assert.equal(retourEnAttente("d|moussa", "v1"), null, "ni un autre vendeur");
    const recu: Record<string, unknown>[] = [];
    const r = await envoyerRetour(g!, (async (_c: string, p: Record<string, unknown>) => { recu.push(p); return { ...ok, deja_enregistree: true }; }) as never);
    assert.equal(r.etat, "enregistre");
    assert.deepEqual([recu[0].cle, recu[0].venteId, recu[0].articles], ["k1", "v1", g!.params.articles]);
    assert.equal(retourEnAttente("d|awa", "v1"), null, "on sait : plus rien en attente");
  }
});

test("un refus net libère la saisie, une session expirée non", async () => {
  await envoyerRetour(geste("v3"), refuse(REPONSE_COUPEE));
  assert.equal((await envoyerRetour(geste("v3"), refuse("Session expirée — se reconnecter."))).etat, "inconnue");
  assert.ok(retourEnAttente("d|awa", "v3"), "on ne sait toujours pas");
  assert.equal((await envoyerRetour(geste("v3"), refuse("CAISSE_FERMEE"))).etat, "refuse");
  assert.equal(retourEnAttente("d|awa", "v3"), null);
  // La clé reste celle du premier envoi, peut-être écrit ; réussi, une neuve.
  assert.equal(cleDuRetour("d|awa", "v3"), "k1");
  await envoyerRetour(geste("v3"), (async () => ok) as never);
  assert.notEqual(cleDuRetour("d|awa", "v3"), "k1");
  // Une réponse vide ne prouve rien.
  assert.equal((await envoyerRetour(geste("v4"), (async () => null) as never)).etat, "inconnue");
  assert.ok(retourEnAttente("d|awa", "v4"));
});
