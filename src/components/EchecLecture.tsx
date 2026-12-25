// components/EchecLecture.tsx — une lecture a échoué, et ça se voit.
//
// Un échec pris pour du vide ment : « Aucun chèque », « à ouvrir », 0 F,
// ou les chiffres d'avant sous la nouvelle date (E9, H6, H7, H9). Ce bloc
// se met À LA PLACE de ce qui n'a pas pu se lire, jamais à côté.

import { AlertTriangle, RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";

export function EchecLecture({ quoi, erreur, onReessayer, className = "" }: {
  /** « Le journal du 03/11/2026 », « La caisse »… */
  quoi: string;
  erreur: string;
  onReessayer: () => void;
  className?: string;
}) {
  return (
    <div role="alert" data-testid="echec-lecture"
      className={`flex items-start gap-3 rounded-lg border border-border border-l-4 border-l-red-600 bg-card p-4 ${className}`}>
      <AlertTriangle className="h-5 w-5 shrink-0 text-red-600" />
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium">{quoi} : lecture impossible.</p>
        <p className="mt-0.5 text-sm text-muted-foreground break-words">{erreur}</p>
      </div>
      <Button size="sm" variant="outline" onClick={onReessayer}>
        <RefreshCw className="h-3.5 w-3.5 mr-1" /> Réessayer
      </Button>
    </div>
  );
}
