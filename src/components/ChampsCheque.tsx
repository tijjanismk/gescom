// components/ChampsCheque.tsx — un règlement par chèque (D72).
//
// Régler une dette par chèque n'enregistrait que l'argent : aucun chèque
// dans l'écran Chèques, donc rien à déposer, et un retour le lendemain
// sortait des billets pour un chèque que la banque n'avait pas payé.
// Numéro et banque se demandent ici, et le chèque suit le règlement.
import { appeler as invoke } from "@/lib/pont";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

export interface SaisieCheque { numero: string; banque: string }
export const CHEQUE_VIDE: SaisieCheque = { numero: "", banque: "" };
export const chequeIncomplet = (c: SaisieCheque) => !c.numero.trim() || !c.banque.trim();

export function ChampsCheque({ valeur, onChange }: { valeur: SaisieCheque; onChange: (c: SaisieCheque) => void }) {
  return (
    <div className="grid grid-cols-2 gap-2">
      <div>
        <Label htmlFor="cheque-numero">N° du chèque *</Label>
        <Input id="cheque-numero" value={valeur.numero} placeholder="0123456" className="mt-1"
          onChange={e => onChange({ ...valeur, numero: e.target.value })} />
      </div>
      <div>
        <Label htmlFor="cheque-banque">Banque *</Label>
        <Input id="cheque-banque" value={valeur.banque} placeholder="BDM, BOA…" className="mt-1"
          onChange={e => onChange({ ...valeur, banque: e.target.value })} />
      </div>
    </div>
  );
}

/** Enregistre le chèque d'un règlement DÉJÀ écrit. Rend l'avis à montrer
 *  s'il manque : le règlement, lui, est fait. */
export async function suivreCheque(venteId: string, montant: number, client: string, c: SaisieCheque): Promise<string | null> {
  try {
    await invoke("enregistrer_cheque", {
      paiementId: null, venteId, numero: c.numero.trim(), banque: c.banque.trim(), tireur: client,
      montant, dateEmission: null, dateEcheance: null,
    });
    return null;
  } catch (e) {
    return `Le règlement est enregistré, mais pas le chèque n° ${c.numero}.\n${e}\n\nLe compléter dans l'écran Chèques, en haut : « À compléter ».`;
  }
}
