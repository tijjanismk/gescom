// components/ModalMotDePasseProvisoire.tsx — un vendeur a oublié le sien
// (D73). Le patron redonne SON mot de passe : un écran laissé ouvert ne doit
// pas suffire. Le provisoire ne se voit qu'ici, jusqu'à « C'est dit ».
import { useEffect, useState } from "react";
import { Loader2 } from "lucide-react";
import { appeler as invoke } from "@/lib/pont";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

export function ModalMotDePasseProvisoire({ utilisateur, onFermer, onFait }: {
  utilisateur: { id: string; nom: string; pseudo?: string | null } | null;
  onFermer: () => void;
  onFait: (avis: string) => void;
}) {
  const [mdp, setMdp] = useState("");
  const [mien, setMien] = useState("");
  const [erreur, setErreur] = useState("");
  const [travail, setTravail] = useState(false);
  const [fait, setFait] = useState<{ sessions_fermees: number } | null>(null);
  useEffect(() => { setMdp(""); setMien(""); setErreur(""); setFait(null); }, [utilisateur?.id]);
  if (!utilisateur) return null;
  const u = utilisateur;

  async function valider(e: React.FormEvent) {
    e.preventDefault();
    if (mdp.length < 6 || !mien || travail) return;
    setTravail(true); setErreur("");
    try {
      setFait(await invoke<{ sessions_fermees: number }>("reinitialiser_mot_de_passe",
        { utilisateurId: u.id, motDePasse: mdp, monMotDePasse: mien }));
    } catch (err) { setErreur(String(err)); }
    finally { setMien(""); setTravail(false); }
  }
  const fini = () => onFait(`Mot de passe de ${u.nom} remis.`);

  return (
    <Dialog open onOpenChange={o => { if (!o && !travail) (fait ? fini : onFermer)(); }}>
      <DialogContent className="max-w-sm">
        <DialogHeader><DialogTitle>Mot de passe de {u.nom}</DialogTitle></DialogHeader>
        {fait ? (
          <div className="space-y-3 pt-2" role="status">
            <p className="text-sm">À dire à {u.nom} :</p>
            <dl className="rounded-lg border-2 border-primary px-4 py-3 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
              <dt className="text-muted-foreground">Identifiant</dt><dd className="font-mono font-semibold">{u.pseudo}</dd>
              <dt className="text-muted-foreground">Mot de passe</dt><dd className="font-mono font-semibold">{mdp}</dd>
            </dl>
            <p className="text-sm text-muted-foreground">
              Gescom lui en demandera un nouveau dès qu'il se connecte.
              {fait.sessions_fermees > 0 && " Il a été déconnecté là où il était entré."}
            </p>
            <Button className="w-full" onClick={fini}>C'est dit</Button>
          </div>
        ) : (
          <form onSubmit={valider} className="space-y-3 pt-2">
            <div>
              <Label htmlFor="mdp-provisoire">Mot de passe provisoire <span className="text-xs text-muted-foreground">(6 caractères au moins)</span></Label>
              <Input id="mdp-provisoire" className="mt-1" value={mdp} autoFocus autoComplete="off" onChange={e => setMdp(e.target.value)} />
              <p className="text-xs text-muted-foreground mt-1">À lui dire. Il devra en choisir un autre, à lui seul.</p>
            </div>
            <div>
              <Label htmlFor="mdp-mien">Votre mot de passe à vous</Label>
              <Input id="mdp-mien" type="password" className="mt-1" value={mien} autoComplete="current-password" onChange={e => setMien(e.target.value)} />
            </div>
            {erreur && <p className="text-sm text-destructive" role="alert">{erreur}</p>}
            <div className="flex gap-2">
              <Button type="button" variant="outline" className="flex-1" onClick={onFermer} disabled={travail}>Annuler</Button>
              <Button type="submit" className="flex-1" disabled={mdp.length < 6 || !mien || travail}>
                {travail ? <Loader2 className="h-4 w-4 animate-spin" /> : "Remettre"}
              </Button>
            </div>
          </form>
        )}
      </DialogContent>
    </Dialog>
  );
}
