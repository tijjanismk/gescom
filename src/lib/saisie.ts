// lib/saisie.ts — lire une quantité, une remise, un plafond tapés.
//
// Ce qui ne se lit pas rend `null` : l'écran le redemande, il ne devine
// pas. Une quantité effacée valait 1, un prix à 0 redevenait le prix de
// la fiche, « 2,5 » % comptait pour 2 (E8, E10). Le serveur juge ensuite
// la même saisie (D27).
//
// Pur : vérifié par `saisie.test.ts`. Les montants : `montant.ts`.
import { lireMontant } from "./montant.ts";

/** Un nombre tapé, virgule ou point pour les décimales. */
function lireDecimal(texte: string): number | null {
  const t = texte.replace(/\s/g, "").replace(",", ".");
  return /^(\d+\.?\d*|\.\d+)$/.test(t) ? Number(t) : null;
}

/** Une quantité plus grande que zéro, ou `null`. */
export function lireQuantite(texte: string): number | null {
  return lireDecimal(texte) || null;
}

/** Un pourcentage de 0 à 100, ou `null`. */
export function lirePourcentage(texte: string): number | null {
  const n = lireDecimal(texte);
  return n !== null && n <= 100 ? n : null;
}

export type LigneSaisie =
  | { ok: true; quantite: number; prix: number; montant: number }
  | { ok: false; motif: string };

/** La ligne telle qu'elle est tapée : l'aperçu et le panier lisent la
 *  même. Un prix à 0 est un cadeau, un prix effacé est un oubli. */
export function lireLigne(quantite: string, prix: string): LigneSaisie {
  const q = lireQuantite(quantite);
  if (q === null) return { ok: false, motif: "Taper une quantité plus grande que zéro." };
  const p = lireMontant(prix);
  if (p === null) return { ok: false, motif: "Taper le prix, ou 0 pour un cadeau." };
  return { ok: true, quantite: q, prix: p, montant: Math.round(p * q) };
}

/** Un plafond : vide = `null` (aucun), illisible = `NaN`. 0 est un plafond.
 *  « 150 » % se lit : c'est le serveur qui le refuse, et le dit. */
export function lirePlafond(texte: string, unite: "%" | "F"): number | null {
  if (texte.trim() === "") return null;
  return (unite === "F" ? lireMontant(texte) : lireDecimal(texte)) ?? NaN;
}

export interface LigneBrute {
  /** Le prix à l'unité avant remise, TTC. */
  puBrut: number;
  quantite: number;
}

/**
 * La remise globale, répartie au prorata sur les prix à l'unité.
 *
 * Le total est toujours celui des lignes une fois baissées : c'est ce qui
 * part au serveur. Le franc ne se divise pas, donc 1 000 F sur 3 pièces à
 * 10 000 F donnent 3 × 9 667 = 29 001. En francs (`auFranc`), on déplace
 * un prix de quelques francs pour retomber juste quand c'est possible ;
 * sinon `appliquee` diffère de la demande et l'écran le dit. En
 * pourcentage on n'y touche pas : un franc de plus sur une ligne peut lui
 * faire dépasser le plafond de remise.
 */
export function repartirRemise(lignes: LigneBrute[], voulue: number, auFranc: boolean) {
  const montant = (pu: number, l: LigneBrute) => Math.round(pu * l.quantite);
  const totalBrut = lignes.reduce((s, l) => s + montant(l.puBrut, l), 0);
  let restant = voulue;
  const prix = lignes.map((l, i) => {
    const brut = montant(l.puBrut, l);
    const part = totalBrut === 0 ? 0
      : i === lignes.length - 1 ? restant : Math.round(voulue * brut / totalBrut);
    restant -= part;
    return Math.max(0, l.quantite > 0 ? Math.round((brut - part) / l.quantite) : l.puBrut);
  });
  const totalDe = () => lignes.reduce((s, l, i) => s + montant(prix[i], l), 0);

  // D'abord une ligne qui comble l'écart à elle seule, sinon deux
  // ensemble (3 pièces de moins, 2 de plus : un franc).
  type Pas = { i: number; pu: number; delta: number };
  let ecart = totalDe() - (totalBrut - voulue);
  while (auFranc && ecart !== 0) {
    const pas: Pas[] = lignes.flatMap((l, i) => [-1, 1, -2, 2, -3, 3]
      .map(d => prix[i] + d)
      .filter(pu => pu >= 0 && pu <= l.puBrut)
      .map(pu => ({ i, pu, delta: montant(pu, l) - montant(prix[i], l) })));
    const reste = (p: Pas) => Math.abs(ecart + p.delta);
    const seul = pas.reduce<Pas | null>((m, p) => reste(p) < (m ? reste(m) : Math.abs(ecart)) ? p : m, null);
    let choix = seul ? [seul] : [];
    if (!seul) {
      const vus = new Map<number, Pas>();
      for (const p of pas) {
        const autre = vus.get(-ecart - p.delta);
        if (autre && autre.i !== p.i) { choix = [autre, p]; break; }
        if (!vus.has(p.delta)) vus.set(p.delta, p);
      }
    }
    if (choix.length === 0) break;
    for (const p of choix) { prix[p.i] = p.pu; ecart += p.delta; }
  }
  const total = totalDe();
  return { prix, totalBrut, total, appliquee: totalBrut - total };
}
