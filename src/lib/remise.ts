// lib/remise.ts — un montant écrit sans devise. Les totaux d'une pièce
// se calculent dans `lib/colonnes.ts` (`totauxSaisie`), nulle part ailleurs (D67).

/** Formate un montant FCFA */
export function fmt(n: number): string {
  return new Intl.NumberFormat("fr-ML").format(n);
}