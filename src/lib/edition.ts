// lib/edition.ts — Gescom simplifié : ce que l'écran ne montre pas (D72).
//
// L'édition est un réglage du DOSSIER, lue avec le menu (`lire_menu`). Le
// serveur la fait respecter (`coeur::edition`) ; ici on évite seulement un
// bouton qui échouerait. Tant qu'elle n'est pas lue, tout se montre : une
// lecture en échec n'enlève rien à une boutique complète.
//
// Ne pas confondre avec « Boutique simple » (lib/menu.ts, D37), qui cache
// des entrées du menu sans rien retirer.
import { useSyncExternalStore } from "react";

export type Edition = "complet" | "simplifie";

/** Les types de pièces que la boutique simplifiée n'a pas. */
export const PIECES_RETIREES: readonly string[] = [
  "devis", "proforma", "commande_client", "bon_livraison", "avoir_client",
  "bon_commande_fournisseur", "bon_reception",
];
/** Les onglets de Paramètres qui partent avec la TVA et les avoirs. */
export const ONGLETS_RETIRES: readonly string[] = ["tva", "avoirs"];
/** Les papiers qu'elle n'imprime pas. « Bon de livraison » reste : son
 *  habillage sert au bon de sortie et au bon d'échange. */
export const PAPIERS_RETIRES: readonly string[] = ["devis", "bon_commande"];

let edition: Edition = "complet";
const abonnes = new Set<() => void>();

export function poserEdition(e: string | undefined): void {
  const nouvelle: Edition = e === "simplifie" ? "simplifie" : "complet";
  if (nouvelle === edition) return;
  edition = nouvelle;
  abonnes.forEach(f => f());
}

export const estSimplifie = (): boolean => edition === "simplifie";

/** Vrai dans une boutique simplifiée ; l'écran se redessine quand on le sait. */
export function useSimplifie(): boolean {
  return useSyncExternalStore(
    f => { abonnes.add(f); return () => { abonnes.delete(f); }; },
    estSimplifie,
  );
}
