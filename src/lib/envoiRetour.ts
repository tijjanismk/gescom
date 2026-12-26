// lib/envoiRetour.ts — envoyer un retour une seule fois (D71).
//
// Même règle que la vente (`envoiVente.ts`) : la réponse du serveur peut
// se perdre après l'écriture, et un retour partiel recommencé rendait
// l'argent et la marchandise deux fois. Le geste porte une clé ; sans
// réponse, on renvoie LE MÊME geste, jamais une saisie refaite.
//
// Le geste sans réponse est gardé ICI, par vente, et non dans la fenêtre :
// la fermer, changer d'écran ou retomber sur une liste non relue tirait
// une clé neuve, et le retour repartait. Rouvrir la vente le retrouve.
//
// Pur (le serveur est passé en paramètre) : vérifié par `envoiRetour.test.ts`.
import { nouvelleCle } from "./envoiVente.ts";
import { reponsePerdue } from "./reponse.ts";

export interface LigneDite { article_nom: string; unite_libelle: string; quantite: number }

export interface EnvoiRetour {
  cle: string;
  venteId: string;
  /** Dossier et personne, comme pour une vente. */
  session: string;
  mode: "remboursement" | "avoir" | "echange";
  /** Les paramètres de `enregistrer_retour_groupe`, tels qu'ils partent. */
  params: Record<string, unknown>;
  /** Pour dire le geste à l'écran et sur le bon d'échange. */
  rendu: LigneDite[];
  remis: LigneDite[];
}

export interface ResultatRetour {
  montant_credit: number; part_creance: number; part_client: number;
  part_especes: number; part_avoir: number; reliquat: number;
  numero_avoir: string | null;
  /** D72 : les chèques que le client reprend. */
  cheques_rendus?: { numero: string; montant: number }[];
  /** Le premier envoi était passé : rien n'a été refait. */
  deja_enregistree?: boolean;
}

export type IssueRetour =
  | { etat: "enregistre"; resultat: ResultatRetour }
  | { etat: "refuse"; raison: string }
  | { etat: "inconnue"; raison: string };

const enAttente = new Map<string, EnvoiRetour>();
// La clé d'un envoi qui n'a pas abouti sert encore à cette vente : un
// refus rendu avant la recherche de la clé (droit retiré, horloge, session)
// ne prouve pas que le premier envoi n'est pas passé. Si rien n'est écrit,
// elle vaut une clé neuve ; sinon le serveur retrouve le geste.
const cles = new Map<string, string>();
const rang = (session: string, venteId: string) => `${session} ${venteId}`;

export function cleDuRetour(session: string, venteId: string): string {
  return cles.get(rang(session, venteId)) ?? nouvelleCle();
}

/** Le retour de cette vente dont on n'a jamais su s'il est passé. */
export function retourEnAttente(session: string, venteId: string): EnvoiRetour | null {
  return enAttente.get(rang(session, venteId)) ?? null;
}

export async function envoyerRetour(
  e: EnvoiRetour,
  appeler: <T>(commande: string, params?: Record<string, unknown>) => Promise<T>,
): Promise<IssueRetour> {
  const r = rang(e.session, e.venteId);
  cles.set(r, e.cle);
  try {
    const resultat = await appeler<ResultatRetour | null>(
      "enregistrer_retour_groupe", { ...e.params, venteId: e.venteId, cle: e.cle });
    if (!resultat || typeof resultat.montant_credit !== "number") {
      enAttente.set(r, e);
      return { etat: "inconnue", raison: "Réponse du serveur illisible." };
    }
    enAttente.delete(r);
    cles.delete(r);
    return { etat: "enregistre", resultat };
  } catch (x) {
    const raison = String(x);
    if (reponsePerdue(x)) {
      enAttente.set(r, e);
      return { etat: "inconnue", raison };
    }
    // Refusé : la saisie se libère, la clé reste (voir plus haut). Une
    // session expirée ne dit rien : le geste attend toujours.
    if (enAttente.has(r) && raison.startsWith("Session expirée")) return { etat: "inconnue", raison };
    enAttente.delete(r);
    return { etat: "refuse", raison };
  }
}
