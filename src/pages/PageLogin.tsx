import { useEffect, useState } from "react";
import {
  appeler as invoke, connecterServeur, choisirDossier, enReseau, etatReseau, sante,
  type DossierOuvrable,
} from "@/lib/pont";
import { Store, Eye, EyeOff, Loader2, Lock, User, Network, ServerOff } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { MotDePasseOublie } from "@/components/MotDePasseOublie";
import { confirmerCode } from "@/components/CodeSecours";

export interface UtilisateurConnecte {
  id: string;
  nom: string;
  /**
   * Le nom du rôle, pour l'afficher. Il n'est PLUS une énumération :
   * le commerçant crée les rôles qu'il veut, et l'écran ne doit rien
   * décider à partir de ce texte — c'est `permissions` qui tranche.
   */
  role: string;
  /** Ce que cette personne a le droit de faire. Voir `lib/droits.ts`. */
  permissions: string[];
  doit_changer_mdp: boolean;
}

interface PageLoginProps {
  onConnecte: (utilisateur: UtilisateurConnecte) => void;
  /** Gescom Équipe se présente sous son nom (PLAN-EQUIPE, D28). */
  titre?: string;
  sousTitre?: string;
  /**
   * D55 : « Réglage du serveur », avant connexion — chercher le serveur
   * ou taper son adresse quand il a changé de port ou d'IP. Donné par
   * une caisse d'un autre poste et par Gescom Équipe ; pas par le poste
   * qui garde la base (son serveur est ici, rien à régler).
   */
  onReglageServeur?: () => void;
}

export function PageLogin({ onConnecte, titre = "Gescom", sousTitre = "Gestion commerciale", onReglageServeur }: PageLoginProps) {
  const [identifiant, setIdentifiant] = useState("");
  const [motDePasse, setMotDePasse] = useState("");
  const [visible, setVisible] = useState(false);
  const [chargement, setChargement] = useState(false);
  const [erreur, setErreur] = useState("");
  // D73 : « Mot de passe oublié ? » prend la place du formulaire.
  const [oublie, setOublie] = useState(false);
  // Le nouveau code, écrit sur papier : confirmé dès que la session existe.
  const [aConfirmer, setAConfirmer] = useState<{ pseudo: string; cree_le: string } | null>(null);
  // v3 : plusieurs dossiers et aucun mémorisé — le serveur a ouvert la
  // session sans dossier, on demande lequel. Un seul dossier : cet
  // écran n'apparaît jamais (plan multi-société, décision 3).
  const [aChoisir, setAChoisir] = useState<{ dossiers: DossierOuvrable[]; utilisateur: UtilisateurConnecte } | null>(null);
  const [memoriser, setMemoriser] = useState(true);
  const [choixEnCours, setChoixEnCours] = useState<string | null>(null);
  // D43 : une base neuve le dit, avec le compte d'usine — il est déjà
  // public (manuel), et le patron le change dans l'assistant qui suit.
  const [baseNeuve, setBaseNeuve] = useState(false);
  // D55 : le serveur ne répond pas — le dire ici, avant qu'on tape un mot
  // de passe pour rien, avec le réglage à côté. `null` : pas encore su.
  const [injoignable, setInjoignable] = useState<boolean | null>(null);
  function sonder() {
    if (!enReseau()) return;
    setInjoignable(null);
    sante()
      .then(s => {
        setInjoignable(false);
        setBaseNeuve(!!(s as { assistant_a_faire?: boolean })?.assistant_a_faire);
      })
      .catch(() => setInjoignable(true));
  }
  useEffect(sonder, []);

  async function handleChoixDossier(d: DossierOuvrable) {
    if (!aChoisir) return;
    setChoixEnCours(d.id);
    setErreur("");
    try {
      const { role, permissions } = await choisirDossier(d.id, memoriser);
      if (aConfirmer) await confirmerCode(aConfirmer.cree_le);
      onConnecte({ ...aChoisir.utilisateur, role, permissions });
    } catch (err) {
      setErreur(typeof err === "string" ? err : "Impossible d'ouvrir ce dossier");
    } finally {
      setChoixEnCours(null);
    }
  }

  async function handleConnexion(e?: React.FormEvent) {
    e?.preventDefault();
    if (!identifiant.trim() || !motDePasse) return;

    setChargement(true);
    setErreur("");

    try {
      // En poste caisse, c'est le SERVEUR qui authentifie : la base des
      // utilisateurs est chez lui. Vérifier ici contre une base locale
      // vide refuserait tout le monde, et vérifier contre une base
      // locale pleine laisserait entrer avec un mot de passe que le
      // patron a peut-être changé depuis.
      if (enReseau()) {
        const id = await connecterServeur(identifiant.trim(), motDePasse);
        const code = aConfirmer?.pseudo === identifiant.trim() ? aConfirmer.cree_le : null;
        const utilisateur = {
          id: id.utilisateur_id,
          nom: id.utilisateur_nom,
          role: id.role,
          permissions: id.permissions ?? [],
          doit_changer_mdp: id.doit_changer_mdp,
        };
        if (!id.dossier_id && (id.dossiers?.length ?? 0) > 1) {
          setAChoisir({ dossiers: id.dossiers ?? [], utilisateur });
          return;
        }
        if (code) await confirmerCode(code);
        onConnecte(utilisateur);
        return;
      }
      const utilisateur = await invoke<UtilisateurConnecte>("connexion", {
        identifiant: identifiant.trim(),
        motDePasse: motDePasse,
      });
      onConnecte(utilisateur);
    } catch (err) {
      setErreur(typeof err === "string" ? err : "Identifiant ou mot de passe incorrect");
      setMotDePasse("");
    } finally {
      setChargement(false);
    }
  }

  if (aChoisir) {
    return (
      <div className="h-screen flex flex-col items-center justify-center bg-background p-8">
        <div className="w-full max-w-sm space-y-4">
          <div>
            <h1 className="text-xl font-bold">Bonjour {aChoisir.utilisateur.nom}</h1>
            <p className="text-sm text-muted-foreground">Quel dossier ouvrir ?</p>
          </div>
          <div className="space-y-2">
            {aChoisir.dossiers.map(d => (
              <button key={d.id} type="button"
                onClick={() => handleChoixDossier(d)}
                disabled={choixEnCours !== null}
                className="w-full text-left rounded-md border border-border px-4 py-3
                           hover:bg-accent transition-colors disabled:opacity-60">
                <div className="font-medium">{d.societe}</div>
                <div className="text-xs text-muted-foreground font-mono">{d.code}</div>
              </button>
            ))}
          </div>
          <label className="flex items-center gap-2 text-sm">
            <input type="checkbox" checked={memoriser} onChange={e => setMemoriser(e.target.checked)} />
            Ouvrir celui-ci directement la prochaine fois
          </label>
          {erreur && <p className="text-sm text-destructive">{erreur}</p>}
          <p className="text-xs text-muted-foreground">
            Pour changer de dossier plus tard : se déconnecter, puis se reconnecter.
          </p>
        </div>
      </div>
    );
  }

  return (
    <div className="min-h-screen flex flex-col items-center justify-center bg-background p-8">

      {enReseau() && (
        <div className="mb-4 rounded-md border border-border bg-muted/40 px-3 py-1.5
                        text-xs text-muted-foreground">
          {etatReseau().mode === "monoposte"
            ? "Ce poste garde la base — serveur de cette machine"
            : "Poste caisse — connexion au serveur"}{" "}
          <span className="font-mono">{etatReseau().serveur}</span>
        </div>
      )}

      {/* Logo */}
      <div className="flex items-center gap-3 mb-10">
        <div className="w-12 h-12 rounded-xl bg-primary flex items-center justify-center">
          <Store className="h-6 w-6 text-primary-foreground" />
        </div>
        <div>
          <h1 className="text-2xl font-bold">{titre}</h1>
          <p className="text-xs text-muted-foreground">{sousTitre}</p>
        </div>
      </div>

      {/* Formulaire */}
      <div className="w-full max-w-sm">
        {oublie ? (
          <MotDePasseOublie identifiantDepart={identifiant.trim()} onRetour={fait => {
            if (fait) { setIdentifiant(fait.pseudo); setAConfirmer(fait); }
            setMotDePasse(""); setErreur(""); setOublie(false);
          }} />
        ) : (
        <div className="space-y-4">

          {baseNeuve && (
            <div className="rounded-md border border-primary/30 bg-primary/5 px-3 py-2 text-sm">
              <p className="font-medium">Première ouverture de Gescom</p>
              <p className="text-muted-foreground">
                Identifiant <span className="font-mono text-foreground">admin</span>, mot de passe{" "}
                <span className="font-mono text-foreground">admin123</span>. Vous le remplacerez juste après,
                en créant le dossier de votre boutique.
              </p>
            </div>
          )}

          <div>
            <Label htmlFor="identifiant">Pseudo ou email</Label>
            <div className="relative mt-1">
              <User className="absolute left-3 top-2.5 h-4 w-4 text-muted-foreground" />
              <Input
                id="identifiant"
                value={identifiant}
                onChange={e => setIdentifiant(e.target.value)}
                placeholder="admin"
                className="pl-9"
                autoFocus
                autoComplete="username"
                onKeyDown={e => e.key === "Enter" && handleConnexion()}
              />
            </div>
          </div>

          <div>
            <Label htmlFor="mot_de_passe">Mot de passe</Label>
            <div className="relative mt-1">
              <Lock className="absolute left-3 top-2.5 h-4 w-4 text-muted-foreground" />
              <Input
                id="mot_de_passe"
                type={visible ? "text" : "password"}
                value={motDePasse}
                onChange={e => setMotDePasse(e.target.value)}
                placeholder="••••••••"
                className="pl-9 pr-9"
                autoComplete="current-password"
                onKeyDown={e => e.key === "Enter" && handleConnexion()}
              />
              <button
                type="button"
                onClick={() => setVisible(!visible)}
                className="absolute right-3 top-2.5 text-muted-foreground hover:text-foreground"
              >
                {visible
                  ? <EyeOff className="h-4 w-4" />
                  : <Eye className="h-4 w-4" />
                }
              </button>
            </div>
          </div>

          {injoignable && (
            <div className="rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2 text-sm space-y-1"
                 role="alert" data-testid="serveur-injoignable">
              <p className="flex items-center gap-2 font-medium text-destructive">
                <ServerOff className="h-4 w-4 shrink-0" />
                Le serveur ne répond pas à <span className="font-mono">{etatReseau().serveur}</span>
              </p>
              <p className="text-muted-foreground">
                {onReglageServeur
                  ? "Il a peut-être changé d'adresse ou de port : le rechercher dans Réglage du serveur. Sinon, vérifier qu'il est démarré sur le poste principal."
                  : "Vérifier que Gescom Serveur est démarré, puis réessayer."}
              </p>
              <div className="flex gap-3">
                <button type="button" className="underline" onClick={sonder}>Réessayer</button>
                {onReglageServeur && (
                  <button type="button" className="underline font-medium" onClick={onReglageServeur}>
                    Réglage du serveur
                  </button>
                )}
              </div>
            </div>
          )}

          {erreur && (
            <p className="text-sm text-destructive text-center">{erreur}</p>
          )}

          <Button
            onClick={() => handleConnexion()}
            disabled={!identifiant.trim() || !motDePasse || chargement}
            className="w-full"
            size="lg"
          >
            {chargement
              ? <Loader2 className="h-4 w-4 animate-spin" />
              : "Se connecter"
            }
          </Button>

          {enReseau() && !baseNeuve && (
            <p className="text-center">
              <button type="button" onClick={() => setOublie(true)}
                className="text-sm text-muted-foreground underline hover:text-foreground">
                Mot de passe oublié ?
              </button>
            </p>
          )}

          {onReglageServeur && (
            <p className="text-center">
              <button type="button" onClick={onReglageServeur} data-testid="lien-reglage-serveur"
                className="inline-flex items-center gap-1.5 text-sm text-muted-foreground underline hover:text-foreground">
                <Network className="h-4 w-4" /> Réglage du serveur
              </button>
            </p>
          )}
        </div>
        )}
      </div>
    </div>
  );
}