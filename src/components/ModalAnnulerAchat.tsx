// components/ModalAnnulerAchat.tsx — annuler un achat, ou y renoncer (D71).
//
// La question tenait dans une boîte « OK / Annuler » où « Annuler »
// voulait dire « prendre l'avoir » : aucun moyen de renoncer, et dans la
// fenêtre Tauri la réponse n'était même pas attendue. Trois issues ici,
// chacune par son nom ; fermer (Échap, clic dehors) ne fait rien.

import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import {
  Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle,
} from "@/components/ui/dialog";
import {
  Select, SelectContent, SelectItem, SelectTrigger, SelectValue,
} from "@/components/ui/select";
import { formaterMontant } from "@/components/ModalsRetour";

const MOYENS: Record<string, string> = {
  especes: "Espèces", orange_money: "Orange Money", moov_money: "Moov Money",
};

export function ModalAnnulerAchat({ numero, paye, divers, onRenoncer, onAnnuler }: {
  /** La facture d'achat à annuler ; `null` : fenêtre fermée. */
  numero: string | null;
  /** Ce qu'on a déjà payé : sans rien payé, rien à se faire rendre.
   *  `null` : la personne ne voit pas les prix, le serveur jugera. */
  paye: number | null;
  /** Le « Fournisseur divers » : on ne lui achète pas à crédit, un avoir
   *  sur lui ne servirait jamais — le serveur n'accepte que l'argent. */
  divers: boolean;
  onRenoncer: () => void;
  /** Le moyen dont le fournisseur rembourse, ou `null` : en avoir. */
  onAnnuler: (moyen: string | null) => void;
}) {
  const [moyen, setMoyen] = useState("especes");
  useEffect(() => { setMoyen("especes"); }, [numero]);

  return (
    <Dialog open={numero !== null} onOpenChange={o => { if (!o) onRenoncer(); }}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>Annuler l'achat {numero} ?</DialogTitle>
          <DialogDescription>
            La marchandise repart chez le fournisseur et sort du stock.
            {paye === 0 && " Rien ne lui a été payé : la dette s'efface."}
            {!!paye && ` Vous lui avez déjà payé ${formaterMontant(paye)} ; ce qui a déjà été rendu sera déduit.`}
          </DialogDescription>
        </DialogHeader>
        <div className="space-y-3 pt-1">
          {paye !== 0 && (
            <div className="rounded-md border border-border p-3 space-y-2">
              <div className="flex items-center justify-between gap-2">
                <Label htmlFor="moyen-rendu">Il me rend l'argent en</Label>
                <Select value={moyen} onValueChange={v => { if (v) setMoyen(v); }}>
                  <SelectTrigger id="moyen-rendu" className="h-9 w-40">
                    <SelectValue>{MOYENS[moyen]}</SelectValue>
                  </SelectTrigger>
                  <SelectContent>
                    {Object.entries(MOYENS).map(([v, nom]) => (
                      <SelectItem key={v} value={v}>{nom}</SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
              <Button variant="outline" className="w-full" onClick={() => onAnnuler(moyen)}>
                Annuler l'achat, il me rembourse
              </Button>
            </div>
          )}
          {!divers && (
            <Button variant="outline" className="w-full" onClick={() => onAnnuler(null)}>
              {paye !== 0 ? "Annuler l'achat, il me garde un avoir" : "Annuler l'achat"}
            </Button>
          )}
          <Button className="w-full" autoFocus onClick={onRenoncer}>
            Ne rien annuler
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
