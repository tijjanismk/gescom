// components/MotDePasseOublie.tsx — « Mot de passe oublié ? » (D73).
//
// Le patron revient avec son code de secours. Un vendeur n'en a pas : le
// patron lui remet un mot de passe provisoire.
import { useState } from "react";
import { ArrowLeft, Loader2 } from "lucide-react";
import { reprendreAvecCode } from "@/lib/pont";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { CodeAEcrire } from "@/components/CodeSecours";

export function MotDePasseOublie({ identifiantDepart, onRetour }: {
  identifiantDepart: string;
  /** Retour à la connexion ; `fait` : le mot de passe est changé, et le
   *  nouveau code écrit — à confirmer une fois connecté. */
  onRetour: (fait?: { pseudo: string; cree_le: string }) => void;
}) {
  const [identifiant, setIdentifiant] = useState(identifiantDepart);
  const [code, setCode] = useState("");
  const [mdp, setMdp] = useState("");
  const [mdp2, setMdp2] = useState("");
  const [erreur, setErreur] = useState("");
  const [travail, setTravail] = useState(false);
  const [fini, setFini] = useState<{ pseudo: string; nouveau_code: string; cree_le: string } | null>(null);
  const [ecrit, setEcrit] = useState(false);

  const pret = identifiant.trim() !== "" && code.trim() !== "" && mdp.length >= 6 && mdp === mdp2;

  async function valider(e: React.FormEvent) {
    e.preventDefault();
    if (!pret || travail) return;
    setTravail(true); setErreur("");
    try {
      setFini(await reprendreAvecCode(identifiant.trim(), code, mdp));
    } catch (err) {
      setErreur(typeof err === "string" ? err : "Le serveur n'a pas répondu.");
    } finally { setTravail(false); }
  }

  if (fini) return (
    <div className="space-y-4">
      <div role="status">
        <h2 className="text-lg font-semibold">Mot de passe changé</h2>
        <p className="text-sm text-muted-foreground">
          L'ancien code ne marche plus : jeter ce papier. Voici le nouveau.
        </p>
      </div>
      <CodeAEcrire code={fini.nouveau_code} ecrit={ecrit} onEcrit={setEcrit} />
      <Button className="w-full" size="lg" disabled={!ecrit} onClick={() => onRetour(fini)}>Se connecter</Button>
    </div>
  );

  return (
    <form onSubmit={valider} className="space-y-4">
      <div>
        <h2 className="text-lg font-semibold">Mot de passe oublié</h2>
        <p className="text-sm text-muted-foreground">
          <strong className="text-foreground">Patron</strong> : prendre le papier où est écrit votre code de secours.
        </p>
        <p className="text-sm text-muted-foreground">
          <strong className="text-foreground">Vendeur</strong> : demander au patron. Il vous donne un nouveau mot de passe
          dans Paramètres → Utilisateurs.
        </p>
      </div>
      <div>
        <Label htmlFor="oubli-identifiant">Pseudo ou email</Label>
        <Input id="oubli-identifiant" className="mt-1" value={identifiant} autoComplete="username"
          autoFocus={!identifiantDepart} onChange={e => setIdentifiant(e.target.value)} />
      </div>
      <div>
        <Label htmlFor="oubli-code">Code de secours</Label>
        <Input id="oubli-code" className="mt-1 font-mono uppercase" value={code} placeholder="XXXX-XXXX-XXXX-XXXX"
          autoComplete="off" spellCheck={false} autoFocus={!!identifiantDepart} onChange={e => setCode(e.target.value)} />
      </div>
      <div>
        <Label htmlFor="oubli-mdp">Nouveau mot de passe <span className="text-xs text-muted-foreground">(6 caractères au moins)</span></Label>
        <Input id="oubli-mdp" type="password" className="mt-1" value={mdp} autoComplete="new-password" onChange={e => setMdp(e.target.value)} />
      </div>
      <div>
        <Label htmlFor="oubli-mdp2">Le même, une seconde fois</Label>
        <Input id="oubli-mdp2" type="password" className="mt-1" value={mdp2} autoComplete="new-password" onChange={e => setMdp2(e.target.value)} />
        {mdp2 && mdp !== mdp2 && <p className="text-xs text-destructive mt-1">Les deux mots de passe sont différents.</p>}
      </div>
      {erreur && <p className="text-sm text-destructive" role="alert">{erreur}</p>}
      <Button type="submit" className="w-full" size="lg" disabled={!pret || travail}>
        {travail ? <Loader2 className="h-4 w-4 animate-spin" /> : "Changer mon mot de passe"}
      </Button>
      <p className="text-center">
        <button type="button" onClick={() => onRetour()}
          className="inline-flex items-center gap-1.5 text-sm text-muted-foreground underline hover:text-foreground">
          <ArrowLeft className="h-4 w-4" /> Retour à la connexion
        </button>
      </p>
      <p className="text-xs text-muted-foreground">
        Code perdu, ou jamais créé : appeler votre installateur Gescom. Il remet un mot de passe sur l'ordinateur qui garde les données.
      </p>
    </form>
  );
}
