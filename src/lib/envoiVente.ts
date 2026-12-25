// lib/envoiVente.ts — envoyer une vente une seule fois (E1).
//
// La réponse du serveur peut se perdre après l'écriture. L'écran disait
// alors « Erreur » et gardait le panier : le caissier revalidait, deux
// ventes. Trois règles :
//
//   1. La vente porte une CLÉ, tirée quand le panier commence. Un second
//      envoi avec la même clé rend la première vente, sans rien réécrire.
//      (Un serveur qui ne connaît pas `cle` l'ignore.)
//   2. Refus et réponse perdue sont deux issues différentes. Sans réponse,
//      on renvoie LE MÊME envoi, pas un panier retouché entre-temps.
//   3. Une fois la vente écrite, plus rien ne dit qu'elle a échoué : le
//      chèque et la facture ont chacun leur avis.
//
// Pur (le serveur est passé en paramètre) : vérifié par `envoiVente.test.ts`.
import { reponsePerdue } from "./reponse.ts";
import type { CreerVenteResultat } from "./types-api.ts";

export interface EnvoiVente {
  cle: string;
  /** Les paramètres de `creer_vente`, tels qu'ils partent. */
  params: Record<string, unknown>;
  /** Pour nommer la vente dans l'avis. */
  total: number;
  client: string;
  /** Dossier et personne : un autre caissier ne renvoie pas cette vente. */
  session: string;
  cheque: { numero: string; banque: string; montant: number } | null;
}

type Appeler = <T>(commande: string, params?: Record<string, unknown>) => Promise<T>;

export type Issue =
  /** `total` : celui de la vente écrite. */
  | { etat: "enregistree"; venteId: string; deja: boolean; total: number }
  | { etat: "refusee"; raison: string }
  | { etat: "inconnue"; raison: string };

/** Un uuid v4. `randomUUID` n'existe que dans une page sûre (https ou
 *  localhost) ; `getRandomValues` existe partout. */
export function nouvelleCle(): string {
  if (typeof crypto.randomUUID === "function") return crypto.randomUUID();
  const o = crypto.getRandomValues(new Uint8Array(16));
  o[6] = (o[6] & 0x0f) | 0x40;
  o[8] = (o[8] & 0x3f) | 0x80;
  const h = Array.from(o, x => x.toString(16).padStart(2, "0")).join("");
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}

/** Le serveur refuse la CLÉ, pas la vente : rien n'est écrit, il en faut
 *  une neuve. Pour tout autre refus on garde la même : si la vente est
 *  passée malgré tout, un second envoi la retrouve. */
export function cleRefusee(raison: string): boolean {
  return raison.startsWith("Clé de vente illisible") || raison.includes("s'enregistrer sous sa clé");
}

/** La clé suit le panier : une par panier, aucune quand il est vide. */
export function cleDuPanier(cle: string | null, nbLignes: number): string | null {
  return nbLignes === 0 ? null : cle ?? nouvelleCle();
}

export async function envoyerVente(e: EnvoiVente, appeler: Appeler): Promise<Issue> {
  try {
    const r = await appeler<Partial<CreerVenteResultat> | null>(
      "creer_vente", { ...e.params, cle: e.cle });
    if (!r?.vente_id) return { etat: "inconnue", raison: "Réponse du serveur illisible." };
    return { etat: "enregistree", venteId: r.vente_id, deja: r.deja_enregistree === true, total: r.total ?? e.total };
  } catch (x) {
    return { etat: reponsePerdue(x) ? "inconnue" : "refusee", raison: String(x) };
  }
}

/** Le chèque et la facture d'une vente ÉCRITE. Ne jette jamais : ce qui
 *  manque se dit dans `avis`. Après un renvoi aussi : la première fois,
 *  l'écran n'a pas pu aller jusque-là. */
export async function completerVente(
  e: EnvoiVente, venteId: string, appeler: Appeler,
): Promise<{ pieceId: string | null; avis: string[] }> {
  const avis: string[] = [];
  if (e.cheque) {
    try {
      await appeler("enregistrer_cheque", {
        paiementId: null, venteId,
        numero: e.cheque.numero, banque: e.cheque.banque || "—", tireur: e.client,
        montant: e.cheque.montant, dateEmission: null, dateEcheance: null,
      });
    } catch (x) {
      avis.push(reponsePerdue(x)
        ? `Vente enregistrée, mais on ne sait pas si le chèque l'est.\n${x}\n\nRegarder dans l'écran Chèques, l'y ajouter s'il manque.`
        : `Vente enregistrée, mais le chèque n'a pas été tracé.\n${x}\n\nL'ajouter dans l'écran Chèques.`);
    }
  }
  let refus: unknown = null;
  try {
    await appeler("creer_facture_depuis_vente", {
      venteId, clientId: e.params.clientId,
      modeReglement: e.params.modeReglement, utilisateurRole: e.params.utilisateurRole,
    });
  } catch (x) { refus = x; }
  // La facture peut être là même si sa réponse s'est perdue : c'est la
  // relecture qui le dit.
  let pieceId: string | null = null;
  try {
    pieceId = await appeler<string | null>("lire_piece_de_vente", { venteId });
  } catch (x) {
    avis.push(`Vente enregistrée, mais la facture ne s'affiche pas.\n${refus ?? x}\n\nLa retrouver dans l'écran Pièces.`);
    return { pieceId: null, avis };
  }
  if (!pieceId) {
    avis.push(`Vente enregistrée, mais la facture n'a pas pu être créée.${refus ? `\n${refus}` : ""}`);
  }
  return { pieceId, avis };
}

// L'envoi sans réponse, gardé hors de l'écran : aller voir l'Historique
// puis revenir ne doit pas le faire oublier.
let enAttente: EnvoiVente | null = null;
export function garderEnvoi(e: EnvoiVente): void { enAttente = e; }
export function oublierEnvoi(): void { enAttente = null; }
export function envoiEnAttente(session: string): EnvoiVente | null {
  return enAttente?.session === session ? enAttente : null;
}
