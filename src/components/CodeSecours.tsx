// components/CodeSecours.tsx — le code de secours du patron (D73).
//
// Le serveur ne garde que l'empreinte : le code se voit une seule fois, ici.
// Il n'est « le » code qu'une fois confirmé écrit ; d'ici là l'ancien papier
// vaut encore, et l'écran continue de dire qu'il en manque un.
import { useEffect, useState } from "react";
import { KeyRound, Loader2 } from "lucide-react";
import { appeler as invoke } from "@/lib/pont";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

export interface CodeDonne { code: string; cree_le: string }
interface EtatCode { possible: boolean; cree_le: string | null; attente: boolean }

/** « Je l'ai écrit. » Sans réponse, le code reste « à refaire » : l'écran le
 *  redira, rien n'est perdu. */
export const confirmerCode = (creeLe: string): Promise<boolean> =>
  invoke("confirmer_code_secours", { creeLe }).then(() => true, () => false);

export function CodeAEcrire({ code, ecrit, onEcrit }: {
  code: string; ecrit: boolean; onEcrit: (v: boolean) => void;
}) {
  return (
    <div className="rounded-lg border-2 border-primary px-4 py-3 space-y-3">
      <div>
        <p className="text-sm font-medium flex items-center gap-2"><KeyRound className="h-4 w-4" /> Votre code de secours</p>
        <p className="mt-2 font-mono text-xl sm:text-2xl font-bold tracking-wide select-all break-words" data-testid="code-secours">{code}</p>
      </div>
      <p className="text-sm">
        L'écrire sur un papier et le garder <strong>chez vous</strong>, pas à la boutique. Il ne sera plus jamais affiché.
        Si vous oubliez votre mot de passe, il vous rendra l'accès. Qui trouve ce papier peut entrer à votre place.
      </p>
      <label className="flex items-center gap-2 text-sm font-medium">
        <input type="checkbox" className="h-4 w-4 accent-primary" checked={ecrit} onChange={e => onEcrit(e.target.checked)} />
        Je l'ai écrit sur un papier
      </label>
    </div>
  );
}

/** Tableau de bord : le patron qui n'a aucun papier. Une boutique installée
 *  avant D73 ne repasse pas par l'assistant. */
export function RappelCodeSecours({ onOuvrir }: { onOuvrir: () => void }) {
  const [manque, setManque] = useState(false);
  useEffect(() => {
    let garde = true;
    invoke<EtatCode>("lire_code_secours")
      .then(e => { if (garde) setManque(e.possible && !e.cree_le); })
      .catch(() => { /* serveur plus ancien : rien à rappeler */ });
    return () => { garde = false; };
  }, []);
  if (!manque) return null;
  return (
    <div role="status" className="flex items-center gap-3 px-3 py-2 text-sm border border-border border-l-4 border-l-orange-600 bg-card">
      <KeyRound className="h-4 w-4 shrink-0" />
      <span className="flex-1">Vous n'avez pas de code de secours. Sans lui, un mot de passe oublié vous laisse dehors.</span>
      <button type="button" onClick={onOuvrir}
        className="shrink-0 px-2.5 py-1 text-xs font-medium border bg-orange-700 text-white border-orange-700 hover:bg-orange-800">
        Créer mon code
      </button>
    </div>
  );
}

/** Paramètres → Utilisateurs : son code, pour le patron. */
export function CarteCodeSecours() {
  const [etat, setEtat] = useState<EtatCode | null>(null);
  const [saisie, setSaisie] = useState(false);
  const [mdp, setMdp] = useState("");
  const [donne, setDonne] = useState<CodeDonne | null>(null);
  const [ecrit, setEcrit] = useState(false);
  const [erreur, setErreur] = useState("");
  const [travail, setTravail] = useState(false);

  // Une relecture en échec garde ce qu'on savait.
  const charger = () => invoke<EtatCode>("lire_code_secours").then(setEtat).catch(e => console.error("Code de secours :", e));
  useEffect(() => { charger(); }, []);

  async function creer(e: React.FormEvent) {
    e.preventDefault();
    if (!mdp || travail) return;
    setTravail(true); setErreur("");
    try {
      setDonne(await invoke<CodeDonne>("creer_code_secours", { motDePasse: mdp }));
      setEcrit(false); setSaisie(false);
    } catch (err) { setErreur(String(err)); }
    finally { setMdp(""); setTravail(false); charger(); }
  }

  async function finir() {
    if (!donne || travail) return;
    setTravail(true);
    const fait = await confirmerCode(donne.cree_le);
    setTravail(false);
    if (!fait) { setErreur("Le serveur n'a pas répondu : garder ce papier et réessayer."); return; }
    setErreur(""); setDonne(null); charger();
  }

  if (!etat?.possible && !donne) return null;
  const ecritLe = etat?.cree_le ? new Date(etat.cree_le).toLocaleDateString("fr-ML") : null;

  return (
    <section aria-label="Code de secours" className={`rounded-lg border px-4 py-3 space-y-3 ${
      ecritLe ? "border-border" : "border-l-4 border-amber-600"}`}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0 flex-1">
          <p className="text-sm font-medium flex items-center gap-2"><KeyRound className="h-4 w-4" /> Code de secours</p>
          <p className="text-xs text-muted-foreground">
            {ecritLe
              ? `Écrit sur papier le ${ecritLe}. Il vous rend l'accès si vous oubliez votre mot de passe.`
              : etat?.attente
                ? "Le dernier code affiché n'a pas été confirmé écrit. En créer un autre et l'écrire."
                : "Vous n'en avez pas. Sans lui, un mot de passe oublié vous laisse dehors."}
          </p>
        </div>
        {!saisie && (
          <Button size="sm" variant={ecritLe ? "outline" : "default"} onClick={() => { setSaisie(true); setErreur(""); }}>
            {ecritLe ? "Nouveau code" : "Créer mon code"}
          </Button>
        )}
      </div>
      {saisie && (
        <form onSubmit={creer} className="space-y-2 max-w-sm">
          {ecritLe && <p className="text-sm">Votre papier actuel ne marchera plus dès que vous aurez écrit le nouveau.</p>}
          <Label htmlFor="secours-mdp">Votre mot de passe actuel</Label>
          <Input id="secours-mdp" type="password" value={mdp} autoFocus autoComplete="current-password"
            onChange={e => setMdp(e.target.value)} />
          <div className="flex gap-2">
            <Button type="button" size="sm" variant="outline" onClick={() => { setSaisie(false); setMdp(""); setErreur(""); }}>Annuler</Button>
            <Button type="submit" size="sm" disabled={!mdp || travail}>
              {travail ? <Loader2 className="h-4 w-4 animate-spin" /> : ecritLe ? "Créer un nouveau code" : "Créer mon code"}
            </Button>
          </div>
        </form>
      )}
      {erreur && !donne && <p className="text-sm text-destructive" role="alert">{erreur}</p>}

      {/* Ne se ferme pas sans la case : fermer, c'est perdre le code. */}
      <Dialog open={!!donne} onOpenChange={() => undefined}>
        <DialogContent className="sm:max-w-lg" showCloseButton={false}>
          <DialogHeader><DialogTitle>À écrire maintenant</DialogTitle></DialogHeader>
          {donne && <CodeAEcrire code={donne.code} ecrit={ecrit} onEcrit={setEcrit} />}
          {erreur && <p className="text-sm text-destructive" role="alert">{erreur}</p>}
          <Button disabled={!ecrit || travail} onClick={finir}>
            {travail ? <Loader2 className="h-4 w-4 animate-spin" /> : "Fermer"}
          </Button>
        </DialogContent>
      </Dialog>
    </section>
  );
}
