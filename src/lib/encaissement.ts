// lib/encaissement.ts — par quelle commande cette personne encaisse une dette.
//
// Deux commandes du serveur font le même geste (même code, mêmes gardes) :
// `regler_creance` pour qui gère les créances, `enregistrer_paiement` pour
// qui a « Encaisser un paiement » — l'employé et le caissier livrés.
// L'écran Pièces n'appelait que la première : leur bouton « Encaisser »
// échouait à tous les coups (D71).
//
// Pur : vérifié par `encaissement.test.ts`.

export type CommandeEncaissement = "regler_creance" | "enregistrer_paiement";

/** `null` : ni l'un ni l'autre droit, le bouton ne se montre pas. */
export function commandeEncaissement(peut: (permission: string) => boolean): CommandeEncaissement | null {
  if (peut("creances:gerer")) return "regler_creance";
  if (peut("paiements:creer")) return "enregistrer_paiement";
  return null;
}

/** Les créances d'UN client, par son identifiant. Le nom ne suffit pas :
 *  deux Awa Traoré voyaient leurs dettes additionnées, et on réglait
 *  celle de l'autre (D71). */
export function creancesDuClient<C extends { client_id: string }>(toutes: C[], clientId: string): C[] {
  return toutes.filter(c => c.client_id === clientId);
}
