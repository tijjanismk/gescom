// Vérifie lib/envoiVente.ts et lib/reponse.ts : `node --test src/lib/envoiVente.test.ts`
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  cleDuPanier, cleRefusee, completerVente, envoiEnAttente, envoyerVente, garderEnvoi, nouvelleCle, oublierEnvoi, type EnvoiVente,
} from "./envoiVente.ts";
import { creerTour, erreurServeur, REPONSE_COUPEE, reponsePerdue, serveurInjoignable } from "./reponse.ts";

const envoi = (): EnvoiVente => ({
  cle: "cle-1", params: { clientId: "c1", modeReglement: "comptant", utilisateurRole: "employe", montantPaye: 1_500 },
  total: 1_500, client: "Awa", session: "d1/u1", cheque: null,
});
/** Un faux serveur : ce qu'il a reçu, et une réponse par commande. */
function serveur(reponses: Record<string, () => unknown>) {
  const recu: [string, Record<string, unknown> | undefined][] = [];
  const appeler = async <T>(c: string, p?: Record<string, unknown>): Promise<T> => {
    recu.push([c, p]);
    return (reponses[c]?.() ?? null) as T;
  };
  return { recu, appeler };
}
const jeter = (e: unknown) => () => { throw e; };

test("E1 : la clé naît avec le panier, dure autant que lui, et meurt avec lui", () => {
  const a = cleDuPanier(null, 1);
  assert.match(a!, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  assert.equal(cleDuPanier(a, 2), a, "une ligne de plus, même vente");
  assert.equal(cleDuPanier(a, 0), null, "panier vidé");
  assert.notEqual(cleDuPanier(null, 1), a, "la vente suivante a la sienne");
  assert.notEqual(nouvelleCle(), nouvelleCle());
});

test("E1 : la vente part avec sa clé", async () => {
  const s = serveur({ creer_vente: () => ({ vente_id: "v1", total: 1_500 }) });
  assert.deepEqual(await envoyerVente(envoi(), s.appeler), { etat: "enregistree", venteId: "v1", deja: false, total: 1_500 });
  assert.equal(s.recu[0][1]?.cle, "cle-1");
});

test("E1 : le second envoi d'une vente déjà écrite la rend, sans erreur", async () => {
  const s = serveur({ creer_vente: () => ({ vente_id: "v1", total: 1_400, deja_enregistree: true }) });
  assert.deepEqual(await envoyerVente(envoi(), s.appeler), { etat: "enregistree", venteId: "v1", deja: true, total: 1_400 },
    "le total est celui de la vente ÉCRITE");
});

test("E1 : réponse perdue n'est pas refus", async () => {
  for (const e of [serveurInjoignable("10.0.0.1:40000"), REPONSE_COUPEE, erreurServeur(502)]) {
    assert.equal((await envoyerVente(envoi(), serveur({ creer_vente: jeter(e) }).appeler)).etat, "inconnue", e);
  }
  assert.equal((await envoyerVente(envoi(), serveur({}).appeler)).etat, "inconnue", "réponse vide");
  const refus = await envoyerVente(envoi(), serveur({ creer_vente: jeter("CAISSE_FERMEE : ouvrir la caisse") }).appeler);
  assert.deepEqual(refus, { etat: "refusee", raison: "CAISSE_FERMEE : ouvrir la caisse" });
  assert.equal(reponsePerdue("Session expirée — se reconnecter."), false);
});

test("E1 : une clé refusée se remplace, les autres refus la gardent", () => {
  // Les deux textes de argent.rs (lot 8).
  assert.ok(cleRefusee("Cette vente n'a pas pu s'enregistrer sous sa clé. Valider de nouveau."));
  assert.ok(cleRefusee("Clé de vente illisible : un uuid est attendu."));
  for (const r of ["CAISSE_FERMEE : ouvrir la caisse", "L'exercice est clos.", "Remise de 12 % — votre plafond est 10 %."]) {
    assert.equal(cleRefusee(r), false, r);
  }
});

test("E1 : la facture ou le chèque qui échoue ne jette rien, il se dit", async () => {
  const e = { ...envoi(), cheque: { numero: "0123", banque: "BDM", montant: 1_500 } };
  const s = serveur({ enregistrer_cheque: jeter("doublon"), creer_facture_depuis_vente: jeter("numéro"), lire_piece_de_vente: () => null });
  const r = await completerVente(e, "v1", s.appeler);
  assert.equal(r.pieceId, null);
  assert.equal(r.avis.length, 2);
  for (const a of r.avis) assert.match(a, /^Vente enregistrée/);
});

test("E1 : la réponse de la facture se perd, mais la facture est là : pas d'alerte", async () => {
  const s = serveur({ creer_facture_depuis_vente: jeter(REPONSE_COUPEE), lire_piece_de_vente: () => "p1" });
  assert.deepEqual(await completerVente(envoi(), "v1", s.appeler), { pieceId: "p1", avis: [] });
  assert.ok(!s.recu.some(([c]) => c === "enregistrer_cheque"), "pas de chèque sans chèque");
});

test("E1 : une facture qu'on n'arrive pas à relire ne fait pas une erreur de vente", async () => {
  const r = await completerVente(envoi(), "v1", serveur({ creer_facture_depuis_vente: () => ({}), lire_piece_de_vente: jeter(REPONSE_COUPEE) }).appeler);
  assert.equal(r.pieceId, null);
  assert.match(r.avis.join(), /^Vente enregistrée/);
});

test("E1 : l'envoi sans réponse se retrouve en revenant sur l'écran, pour la même personne", () => {
  garderEnvoi(envoi());
  assert.equal(envoiEnAttente("d1/u1")?.cle, "cle-1");
  assert.equal(envoiEnAttente("d1/u2"), null, "un autre caissier");
  assert.equal(envoiEnAttente("d2/u1"), null, "un autre dossier");
  oublierEnvoi();
  assert.equal(envoiEnAttente("d1/u1"), null);
});

test("H7 : seule la dernière demande écrit l'écran", () => {
  const tour = creerTour();
  const premiere = tour(), seconde = tour();
  assert.equal(premiere(), false);
  assert.equal(seconde(), true);
});
