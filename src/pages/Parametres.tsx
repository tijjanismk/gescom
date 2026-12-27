import { useState, useEffect } from "react";
import { appeler as invoke } from "@/lib/pont";
import { open } from "@tauri-apps/plugin-dialog";
import {
  HardDrive, Plus, Loader2, Eye, EyeOff,
  FolderOpen, ChevronDown, ChevronRight,
  XCircle, Barcode, Pencil, Shield, KeyRound,
} from "lucide-react";
import { ONGLETS_PARAMETRES } from "@/lib/onglets-parametres";
import { ONGLETS_RETIRES, useSimplifie } from "@/lib/edition";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Badge } from "@/components/ui/badge";
import {
  Dialog, DialogContent, DialogHeader, DialogTitle,
} from "@/components/ui/dialog";
import {
  Select, SelectContent, SelectItem, SelectTrigger, SelectValue,
} from "@/components/ui/select";
import { message } from "@tauri-apps/plugin-dialog";
import { ParametresSociete } from "@/components/ParametresSociete";
import { OngletVentes } from "@/components/ParametresVentes";
import { MoneyInput, parseMontant } from "@/components/MoneyInput";
import { genererManuelHTML } from "@/lib/genererManuel";
import { SelectUnite } from "@/components/SelectUnite";
import { OngletTVA, OngletDettes, OngletIrrecouvrable, OngletAvoirs } from "@/components/OngletChantiers";
import { OngletDepots } from "@/components/OngletDepots";
import { SessionsOuvertes } from "@/components/SessionsOuvertes";
import { OngletCodesBarres } from "@/components/OngletCodesBarres";
import { OngletImportExport } from "@/components/OngletImportExport";
import { OngletReseau } from "@/components/OngletReseau";
import { OngletMenu } from "@/components/OngletMenu";
import { SuiviStockArticle } from "@/components/SuiviStockArticle";
import { ChampSeuil, SeuilArticle, lireSeuil } from "@/components/ChampSeuil";
import { OngletDossiers } from "@/components/OngletDossiers";
import { OngletComptabilite } from "@/components/OngletComptabilite";
import { OngletRoles } from "@/components/OngletRoles";
import { OngletDocuments } from "@/components/OngletDocuments";
import { OngletHorloge } from "@/components/OngletHorloge";
import {
  ModalPermissionsUtilisateur,
} from "@/components/ModalPermissionsUtilisateur";
import { ModalDossiersUtilisateur } from "@/components/EditeurDossiersUtilisateur";
import { ModalMotDePasseProvisoire } from "@/components/ModalMotDePasseProvisoire";
import { CarteCodeSecours } from "@/components/CodeSecours";
import { peut } from "@/lib/droits";
import { UTILISATEUR_ACTIF } from "@/App";

// =====================================================================
//  Types
// =====================================================================

interface Categorie { id: string; nom: string; }
interface Unite {
  id: string; libelle: string; facteur: number; prix_reference: number;
  // EAN propre au conditionnement : le carton a le sien (D45).
  code_barre?: string | null;
}
interface ArticleComplet {
  id: string; nom: string; unite_base: string;
  dernier_prix_achat?: number; unites: Unite[];
  /** D36 : false = le stock de l'article n'est pas suivi. */
  gere_en_stock?: boolean;
  /** D45 : son seuil d'alerte ; null = celui du dossier. */
  seuil_alerte?: number | null;
}
interface Utilisateur {
  id: string; nom: string; role: string;
  pseudo?: string; email?: string;
  derniere_connexion?: string; actif: boolean;
}
/** Le strict nécessaire pour masquer le bouton des rôles qui donnent tout. */
interface RolePourPermissions {
  id: string; nom: string; acces_total: boolean; protege: boolean;
}
interface CopieSauvegarde { nom: string; date: string; taille: number }

interface ConfigSauvegarde {
  dossier_sauvegarde?: string;
  sauvegarde_auto: boolean;
  derniere_sauvegarde?: string;
  /** Le dossier où le serveur copie vraiment (25/09). */
  dossier_effectif?: string;
  derniere_copie?: CopieSauvegarde | null;
  copies?: CopieSauvegarde[];
  heures_entre_copies?: number;
}

function fmt(n: number): string {
  return new Intl.NumberFormat("fr-ML").format(n) + " F";
}

// =====================================================================
//  Onglets disponibles selon le rôle
// =====================================================================

// Chaque onglet dit DE QUOI il a besoin.
//
// C'etait deux listes figees, choisies par `role === "patron"`. Depuis
// que le commercant cree ses propres roles, ca ne tenait plus : un
// « caissier » tombait dans la liste de l'employe, et un role fabrique
// a la main n'avait droit a rien.
//
// L'onglet s'affiche si la personne a la permission. Rien de plus :
// c'est la meme liste blanche que le noyau, vue de l'ecran.
const ONGLETS = ONGLETS_PARAMETRES;

// =====================================================================
//  Modal : Nouvel utilisateur
// =====================================================================

function ModalNouvelUtilisateur({
  ouvert, onFermer, onCreer,
}: { ouvert: boolean; onFermer: () => void; onCreer: () => void }) {
  const [nom, setNom] = useState("");
  const [pseudo, setPseudo] = useState("");
  const [email, setEmail] = useState("");
  const [mdp, setMdp] = useState("");
  const [role, setRole] = useState("employe");
  // Les vrais roles, pas deux valeurs ecrites en dur : le commercant
  // cree les siens, et un role absent de cette liste serait
  // inattribuable depuis l'ecran qui sert justement a attribuer.
  const [roles, setRoles] = useState<{ nom: string; description: string }[]>([]);

  // Charges a l'ouverture du modal, pas au montage : la liste peut
  // avoir change depuis l'onglet « Roles », juste a cote.
  useEffect(() => {
    if (!ouvert) return;
    invoke<{ nom: string; description: string }[]>("lire_roles")
      .then(r => {
        setRoles(r);
        // Si « employe » n'existe plus — le commercant a pu le
        // supprimer — on se rabat sur le premier role venu plutot que
        // de laisser un choix vide qui echouerait a l'enregistrement.
        if (!r.some(x => x.nom === "employe") && r.length > 0) {
          setRole(r[0].nom);
        }
      })
      .catch(() => setRoles([]));
  }, [ouvert]);
  const [visible, setVisible] = useState(false);
  const [chargement, setChargement] = useState(false);

  async function handleCreer() {
    if (!nom.trim() || !pseudo.trim() || mdp.length < 6) return;
    setChargement(true);
    try {
      await invoke("creer_utilisateur", {
        nom: nom.trim(),
        pseudo: pseudo.trim(),
        email: email.trim() || null,
        motDePasse: mdp,
        roleNom: role,
        auteurId: UTILISATEUR_ACTIF?.id ?? "system",
      });
      setNom(""); setPseudo(""); setEmail(""); setMdp(""); setRole("employe");
      onCreer();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    } finally {
      setChargement(false);
    }
  }

  return (
    <Dialog open={ouvert} onOpenChange={onFermer}>
      <DialogContent className="max-w-sm">
        <DialogHeader><DialogTitle>Nouvel utilisateur</DialogTitle></DialogHeader>
        <div className="space-y-3 pt-2">
          <div>
            <Label>Nom complet *</Label>
            <Input value={nom} onChange={e => setNom(e.target.value)}
              placeholder="Prénom Nom" autoFocus className="mt-1" />
          </div>
          <div className="grid grid-cols-2 gap-2">
            <div>
              <Label>Pseudo *</Label>
              <Input value={pseudo} onChange={e => setPseudo(e.target.value)}
                placeholder="jean" className="mt-1" />
            </div>
            <div>
              <Label>Rôle *</Label>
              <Select value={role} onValueChange={v => { if (v) setRole(v); }}>
                <SelectTrigger className="mt-1"><SelectValue /></SelectTrigger>
                <SelectContent>
                  {roles.map(r => (
                    <SelectItem key={r.nom} value={r.nom}>
                      {r.nom}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          </div>
          <div>
            <Label>Email</Label>
            <Input value={email} onChange={e => setEmail(e.target.value)}
              placeholder="jean@boutique.ml" className="mt-1" />
          </div>
          <div>
            <Label>
              Mot de passe *
              <span className="text-xs text-muted-foreground ml-1">(min. 6 car.)</span>
            </Label>
            <div className="relative mt-1">
              <Input type={visible ? "text" : "password"}
                value={mdp} onChange={e => setMdp(e.target.value)}
                placeholder="••••••" />
              <button type="button" onClick={() => setVisible(!visible)}
                className="absolute right-3 top-2.5 text-muted-foreground">
                {visible ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
              </button>
            </div>
            {mdp && mdp.length < 6 && (
              <p className="text-xs text-red-500 mt-1">Minimum 6 caractères</p>
            )}
          </div>
          <div className="flex gap-2 pt-1">
            <Button variant="outline" onClick={onFermer} className="flex-1">Annuler</Button>
            <Button
              onClick={handleCreer}
              disabled={!nom.trim() || !pseudo.trim() || mdp.length < 6 || chargement}
              className="flex-1">
              {chargement ? <Loader2 className="h-4 w-4 animate-spin" /> : "Créer"}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

// =====================================================================
//  Onglet : Utilisateurs
// =====================================================================

function OngletUtilisateurs() {
  const [utilisateurs, setUtilisateurs] = useState<Utilisateur[]>([]);
  const [chargement, setChargement] = useState(true);
  const [modalNouvel, setModalNouvel] = useState(false);
  const [modalPermissions, setModalPermissions] = useState<Utilisateur | null>(null);
  // v3, C-2 : dans quels dossiers une personne entre. Le bouton n'existe
  // qu'avec plusieurs dossiers ; il vaut aussi pour un patron.
  const [modalDossiers, setModalDossiers] = useState<Utilisateur | null>(null);
  // D73 : quelqu'un a oublié son mot de passe.
  const [modalMdp, setModalMdp] = useState<Utilisateur | null>(null);
  const [plusieursDossiers, setPlusieursDossiers] = useState(false);
  // Les rôles qui donnent tout (acces_total) ou qui sont protégés
  // (superadmin) n'offrent rien à ajuster : le sur-mesure n'y
  // s'applique pas. Un bouton qui échoue est pire que pas de bouton.
  const [rolesComplets, setRolesComplets] = useState<Set<string>>(new Set());
  // C-4 : désactiver ferme les sessions — la liste des sessions se
  // relit après chaque geste.
  const [revision, setRevision] = useState(0);
  const [avis, setAvis] = useState<{ texte: string; erreur?: boolean } | null>(null);

  async function basculerActif(u: Utilisateur) {
    setAvis(null);
    try {
      const r = await invoke<{ actif: boolean; sessions_fermees: number }>(
        "activer_utilisateur", { utilisateurId: u.id, actif: !u.actif });
      setAvis({
        texte: r.actif
          ? `${u.nom} est réactivé.`
          : `${u.nom} est désactivé${r.sessions_fermees
              ? ` — ${r.sessions_fermees} session${r.sessions_fermees > 1 ? "s" : ""} fermée${r.sessions_fermees > 1 ? "s" : ""}`
              : ""}.`,
      });
      await charger();
      setRevision(n => n + 1);
    } catch (e) {
      setAvis({ texte: String(e), erreur: true });
    }
  }

  // Le rond d'attente ne remplace la page que la première fois : il
  // démontait l'onglet, et le code de secours affiché avec lui.
  async function charger() {
    try {
      const [data, roles, dossiers] = await Promise.all([
        invoke<Utilisateur[]>("lire_utilisateurs"),
        invoke<RolePourPermissions[]>("lire_roles"),
        invoke<unknown[]>("lire_dossiers").catch(() => []),
      ]);
      setUtilisateurs(data);
      setPlusieursDossiers(dossiers.length > 1);
      setRolesComplets(new Set(
        roles.filter(r => r.acces_total || r.protege).map(r => r.nom),
      ));
    } catch (e) {
      console.error("Erreur utilisateurs :", e);
    } finally {
      setChargement(false);
    }
  }

  useEffect(() => { charger(); }, []);

  const monRole = utilisateurs.find(u => u.id === UTILISATEUR_ACTIF?.id)?.role ?? "";

  if (chargement) return (
    <div className="flex justify-center py-8">
      <Loader2 className="h-5 w-5 animate-spin text-muted-foreground" />
    </div>
  );

  return (
    <div className="space-y-4 max-w-3xl">
      <div className="flex items-center justify-between">
        <p className="text-sm text-muted-foreground">
          {utilisateurs.length} utilisateur{utilisateurs.length > 1 ? "s" : ""}
        </p>
        <Button size="sm" onClick={() => setModalNouvel(true)}>
          <Plus className="h-4 w-4 mr-1" /> Nouveau
        </Button>
      </div>

      <div className="space-y-2">
        {utilisateurs.map(u => (
          <div key={u.id}
            className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 px-4 py-3
                       border border-border rounded-lg">
            <div className="flex items-center gap-3">
              <div className="w-8 h-8 rounded-full bg-primary/10
                              flex items-center justify-center">
                <span className="text-sm font-medium text-primary">
                  {u.nom[0].toUpperCase()}
                </span>
              </div>
              <div>
                <p className="text-sm font-medium">{u.nom}</p>
                <p className="text-xs text-muted-foreground">
                  {u.pseudo ? `@${u.pseudo}` : ""}
                  {u.email ? ` · ${u.email}` : ""}
                </p>
              </div>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <Badge variant={u.role === "patron" ? "default" : "secondary"}>
                {u.role}
              </Badge>
              {!u.actif && <Badge variant="outline">Inactif</Badge>}
              {u.id !== UTILISATEUR_ACTIF?.id && (
                <Button variant="ghost" size="sm" onClick={() => basculerActif(u)}
                  aria-label={`${u.actif ? "Désactiver" : "Réactiver"} ${u.nom}`}
                  title={u.actif
                    ? "Le compte ne peut plus se connecter ; ses sessions ouvertes sont fermées"
                    : "Le compte peut de nouveau se connecter"}>
                  {u.actif ? "Désactiver" : "Réactiver"}
                </Button>
              )}
              {/* Un compte qui a tous les droits ne se remet que par un
                  autre qui les a aussi — le serveur juge. */}
              {u.id !== UTILISATEUR_ACTIF?.id && u.role !== "superadmin" && u.pseudo && u.actif
                && (!rolesComplets.has(u.role) || rolesComplets.has(monRole)) && (
                <Button variant="outline" size="sm" onClick={() => setModalMdp(u)}
                  aria-label={`Mot de passe de ${u.nom}`}
                  title="Il l'a oublié : lui remettre un mot de passe provisoire">
                  <KeyRound className="h-3.5 w-3.5 mr-1" /> Mot de passe
                </Button>
              )}
              {plusieursDossiers && u.id !== UTILISATEUR_ACTIF?.id && u.role !== "superadmin" && (
                <Button variant="outline" size="sm" onClick={() => setModalDossiers(u)}
                  aria-label={`Dossiers de ${u.nom}`}
                  title="Dans quels dossiers cette personne entre, et avec quel rôle">
                  <FolderOpen className="h-3.5 w-3.5 mr-1" /> Dossiers
                </Button>
              )}
              {!rolesComplets.has(u.role) && (
                <Button variant="outline" size="sm"
                  onClick={() => setModalPermissions(u)}
                  title="Ce que cette personne peut, par-dessus son rôle">
                  <Shield className="h-3.5 w-3.5 mr-1" /> Permissions
                </Button>
              )}
            </div>
          </div>
        ))}
      </div>

      {avis && (
        <p className={`text-sm ${avis.erreur ? "text-red-600" : "text-emerald-700"}`} role="status">
          {avis.texte}
        </p>
      )}

      <CarteCodeSecours />

      <SessionsOuvertes revision={revision} />

      <p className="text-xs text-muted-foreground">
        Une personne à qui le rôle donne tout (patron) ou au rôle
        protégé (superadmin) n'a pas de bouton « Permissions » : le
        sur-mesure ne s'y applique pas.
      </p>

      <ModalNouvelUtilisateur
        ouvert={modalNouvel}
        onFermer={() => setModalNouvel(false)}
        onCreer={() => { setModalNouvel(false); charger(); }}
      />
      <ModalMotDePasseProvisoire utilisateur={modalMdp}
        onFermer={() => setModalMdp(null)}
        onFait={texte => { setModalMdp(null); setAvis({ texte }); setRevision(n => n + 1); }} />
      <ModalDossiersUtilisateur utilisateur={modalDossiers} onFermer={() => setModalDossiers(null)} />
      <ModalPermissionsUtilisateur
        ouvert={modalPermissions !== null}
        utilisateur={modalPermissions}
        onFermer={() => setModalPermissions(null)}
        onEnregistre={() => { setModalPermissions(null); charger(); }}
      />
    </div>
  );
}

// =====================================================================
//  Onglet : Sauvegarde
// =====================================================================

interface Diagnostic {
  corruption: string | null;
  anomalies: { libelle: string; nombre: number }[];
  sain: boolean;
}

/** « il y a 3 h », « il y a 2 jours » — depuis une date locale du serveur. */
function depuis(iso: string): { texte: string; heures: number } {
  const heures = (Date.now() - new Date(iso).getTime()) / 3_600_000;
  if (heures < 1) return { texte: "il y a moins d'une heure", heures };
  if (heures < 48) return { texte: `il y a ${Math.floor(heures)} h`, heures };
  return { texte: `il y a ${Math.floor(heures / 24)} jours`, heures };
}

function fmtCopie(iso: string): string {
  return new Date(iso).toLocaleString("fr-ML", {
    day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit",
  });
}

/**
 * Ce que le dossier contient vraiment (revue du 25/09) : la copie
 * automatique du serveur n'écrit rien au journal, et l'écran croyait
 * donc qu'aucune sauvegarde n'était faite. Rouge au-delà de deux jours :
 * c'est que le serveur n'a pas pu copier (dossier, disque plein…).
 */
function EtatCopies({ config }: { config: ConfigSauvegarde }) {
  const d = config.derniere_copie;
  const age = d ? depuis(d.date) : null;
  const alerte = !d || (age && age.heures > 48);
  return (
    <div className="border border-border rounded-lg p-4 space-y-2" data-testid="etat-copies">
      <p className="text-sm font-medium">Copie automatique</p>
      <p className="text-xs text-muted-foreground">
        Le serveur copie la base chaque jour, dès qu'il est allumé — même si
        l'ordinateur est éteint le soir — et garde les 14 dernières copies.
        Dossier, sur l'ordinateur du serveur :{" "}
        <span className="font-mono break-all">{config.dossier_effectif ?? "—"}</span>
      </p>
      {alerte ? (
        <p className="text-sm text-destructive" role="alert">
          {d
            ? `Dernière copie le ${fmtCopie(d.date)}, ${age!.texte}. Le serveur n'arrive plus à copier : vérifier le dossier (clé USB débranchée, disque plein).`
            : "Aucune copie dans ce dossier pour l'instant. Le serveur en fera une quelques minutes après son démarrage ; ou « Sauvegarder maintenant »."}
        </p>
      ) : (
        <p className="text-sm text-emerald-700">
          Dernière copie le {fmtCopie(d!.date)}, {age!.texte}.
        </p>
      )}
      {(config.copies?.length ?? 0) > 0 && (
        <details className="text-xs">
          <summary className="cursor-pointer text-muted-foreground">
            {config.copies!.length} copie{config.copies!.length > 1 ? "s" : ""} dans le dossier
          </summary>
          <ul className="mt-1.5 space-y-0.5">
            {config.copies!.map(c => (
              <li key={c.nom} className="flex justify-between gap-3 font-mono">
                <span>{fmtCopie(c.date)}</span>
                <span className="text-muted-foreground">{(c.taille / 1024 / 1024).toFixed(1)} Mo</span>
              </li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}

function OngletSauvegarde() {
  const [config, setConfig] = useState<ConfigSauvegarde>({ sauvegarde_auto: false });
  const [chargement, setChargement] = useState(true);
  const [enCours, setEnCours] = useState(false);
  const [diag, setDiag] = useState<Diagnostic | null>(null);
  const [diagEnCours, setDiagEnCours] = useState(false);
  const [manuelEnCours, setManuelEnCours] = useState(false);

  /**
   * Manuel imprimable.
   *
   * Passe par `imprimer_facture` comme tout le reste (D3) : la fenêtre
   * Tauri n'ajoute pas les en-têtes du navigateur. Dans la boîte
   * d'impression, « Enregistrer au format PDF » produit le fichier.
   */
  async function imprimerManuel() {
    setManuelEnCours(true);
    try {
      const [societe, logo] = await Promise.all([
        invoke<{ nom?: string }>("lire_parametres_societe").catch(() => null),
        invoke<string | null>("lire_logo_base64").catch(() => null),
      ]);
      await invoke("imprimer_facture", {
        html: genererManuelHTML(societe, logo),
        nomFichier: "gescom_manuel.html",
      });
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Manuel", kind: "error" });
    } finally {
      setManuelEnCours(false);
    }
  }

  async function verifierBase() {
    setDiagEnCours(true);
    try {
      setDiag(await invoke<Diagnostic>("diagnostiquer_base"));
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Vérification", kind: "error" });
    } finally {
      setDiagEnCours(false);
    }
  }

  async function charger() {
    setChargement(true);
    try {
      const data = await invoke<ConfigSauvegarde>("lire_config_sauvegarde");
      setConfig(data);
    } catch (e) {
      console.error("Erreur config sauvegarde :", e);
    } finally {
      setChargement(false);
    }
  }

  useEffect(() => { charger(); }, []);

  async function choisirDossier() {
    try {
      const dossier = await open({ directory: true, multiple: false });
      if (!dossier || typeof dossier !== "string") return;
      setConfig(prev => ({ ...prev, dossier_sauvegarde: dossier }));
      await invoke("sauvegarder_config_sauvegarde", {
        dossierSauvegarde: dossier,
        sauvegardeAuto: config.sauvegarde_auto,
      });
    } catch (e) {
      console.error("Erreur sélection dossier :", e);
    }
  }

  async function lancerSauvegarde() {
    if (!config.dossier_sauvegarde) {
      await message("Veuillez d'abord choisir un dossier de sauvegarde.",
        { title: "Attention", kind: "warning" });
      return;
    }
    setEnCours(true);
    try {
      const chemin = await invoke<string>("sauvegarder_base", {
        dossierDestination: config.dossier_sauvegarde,
      });
      await charger();
      await message(`Sauvegarde réussie\n${chemin}`,
        { title: "Succès", kind: "info" });
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    } finally {
      setEnCours(false);
    }
  }

  if (chargement) return (
    <div className="flex justify-center py-8">
      <Loader2 className="h-5 w-5 animate-spin text-muted-foreground" />
    </div>
  );

  return (
    <div className="space-y-6 max-w-lg">
      <div className="bg-muted rounded-lg p-4 text-sm text-muted-foreground">
        <p className="font-medium text-foreground mb-1">Protection de vos données</p>
        <p>La sauvegarde copie la base de données complète vers le dossier de votre choix
          (clé USB, disque externe, autre partition).</p>
      </div>

      {/* Manuel — imprimable pour être gardé près de la caisse. Un
          commerçant ne consulte pas un fichier quand la file attend. */}
      <div className="border border-border rounded-lg p-4 space-y-3">
        <div>
          <p className="text-sm font-medium">Manuel d'utilisation</p>
          <p className="text-xs text-muted-foreground">
            Les gestes de la journée, à imprimer et garder au comptoir.
            Dans la fenêtre d'impression, choisir « Enregistrer au format
            PDF » comme imprimante pour en faire un fichier.
          </p>
        </div>
        <Button variant="outline" size="sm"
          onClick={imprimerManuel} disabled={manuelEnCours}>
          {manuelEnCours
            ? <Loader2 className="h-4 w-4 animate-spin" />
            : "Imprimer le manuel"}
        </Button>
      </div>

      {/* Vérification — à faire AVANT de saisir la journée si l'ordinateur
          s'est éteint brutalement. Saisir par-dessus une base abîmée rend
          la restauration inutile. */}
      <div className="border border-border rounded-lg p-4 space-y-3">
        <div>
          <p className="text-sm font-medium">État de la base</p>
          <p className="text-xs text-muted-foreground">
            À vérifier après une coupure de courant, avant de saisir quoi
            que ce soit. L'entretien (réparation, compactage) se fait
            maintenant dans la console du serveur, à côté de la
            sauvegarde : l'écran Administration.
          </p>
        </div>

        <div className="flex gap-2">
          <Button variant="outline" size="sm"
            onClick={verifierBase} disabled={diagEnCours}>
            {diagEnCours
              ? <Loader2 className="h-4 w-4 animate-spin" />
              : "Vérifier la base"}
          </Button>
        </div>

        {diag && diag.sain && (
          <p className="text-sm text-green-700">
            Base saine — aucune anomalie détectée.
          </p>
        )}

        {diag?.corruption && (
          <div className="p-3 rounded-md bg-destructive/10 border
                          border-destructive text-sm">
            <p className="font-medium text-destructive">
              Base endommagée
            </p>
            <p className="text-xs mt-1">
              Ne saisissez plus rien. Restaurez la dernière sauvegarde,
              puis appelez. Détail : {diag.corruption}
            </p>
          </div>
        )}

        {diag && !diag.corruption && diag.anomalies.length > 0 && (
          <div className="p-3 rounded-md bg-card border border-border border-l-4 border-l-orange-600
                          text-sm text-orange-900">
            <p className="font-medium">Écritures incomplètes</p>
            <ul className="text-xs mt-1 space-y-0.5">
              {diag.anomalies.map((a, i) => (
                <li key={i}>• {a.libelle} : {a.nombre}</li>
              ))}
            </ul>
            {/* Le fichier est sain : c'est une opération interrompue,
                pas une corruption. Le dire évite la panique. */}
            <p className="text-xs mt-2">
              Le fichier n'est pas endommagé — une opération s'est
              interrompue en cours de route. Signalez ces chiffres.
            </p>
          </div>
        )}
      </div>

      <div>
        <Label>Dossier de sauvegarde</Label>
        <div className="flex gap-2 mt-1">
          <Input value={config.dossier_sauvegarde ?? ""}
            readOnly placeholder="Aucun dossier sélectionné"
            className="flex-1 text-sm" />
          <Button variant="outline" onClick={choisirDossier}>
            <FolderOpen className="h-4 w-4 mr-2" /> Choisir
          </Button>
        </div>
      </div>

      <EtatCopies config={config} />

      <Button
        onClick={lancerSauvegarde}
        disabled={enCours || !config.dossier_sauvegarde}
        className="w-full">
        {enCours
          ? <><Loader2 className="h-4 w-4 animate-spin mr-2" /> Sauvegarde en cours...</>
          : <><HardDrive className="h-4 w-4 mr-2" /> Sauvegarder maintenant</>
        }
      </Button>
    </div>
  );
}

// =====================================================================
//  Onglet : Articles
// =====================================================================

function OngletArticles() {
  const [articles, setArticles] = useState<ArticleComplet[]>([]);
  const [categories, setCategories] = useState<Categorie[]>([]);
  const [chargement, setChargement] = useState(true);
  const [expandeId, setExpandeId] = useState<string | null>(null);
  const [modalArticle, setModalArticle] = useState(false);

  // Packs (D39) : facteur TOUJOURS en unités de base, jamais emboîté.
  // Base = pièce, carton de 12, pack de 6 cartons -> 1, 12, 72. Pas 6.
  const [modalUnite, setModalUnite] = useState<ArticleComplet | null>(null);
  const [uLibelle, setULibelle] = useState("");
  const [uFacteur, setUFacteur] = useState("");
  const [uPrix, setUPrix] = useState("");
  const [uCodeBarre, setUCodeBarre] = useState("");
  const [uEnCours, setUEnCours] = useState(false);
  // Non-null = on modifie cette unité au lieu d'en créer une.
  const [uEdition, setUEdition] = useState<Unite | null>(null);

  const [nom, setNom] = useState("");
  const [categorieId, setCategorieId] = useState("");
  const [uniteBase, setUniteBase] = useState("pièce");
  const [prixVente, setPrixVente] = useState("");
  // D36 : coché par défaut ; décoché, l'article ne suivra pas son stock.
  const [suivreStock, setSuivreStock] = useState(true);
  // D57 : décocher demande le droit de régler le suivi, dès la création.
  const peutReglerSuivi = peut("parametres:modifier");
  // D45 : vide = le seuil du dossier.
  const [seuil, setSeuil] = useState("");
  const [chargementCreer, setChargementCreer] = useState(false);

  async function charger() {
    setChargement(true);
    try {
      const [a, c] = await Promise.all([
        invoke<ArticleComplet[]>("lire_articles_complets"),
        invoke<Categorie[]>("lire_categories"),
      ]);
      setArticles(a);
      setCategories(c);
    } catch (e) {
      console.error("Erreur articles :", e);
    } finally {
      setChargement(false);
    }
  }

  useEffect(() => { charger(); }, []);

  async function handleCreerArticle() {
    if (!nom.trim() || !prixVente) return;
    setChargementCreer(true);
    try {
      await invoke<string>("creer_article_complet", {
        nom: nom.trim(),
        categorieId: categorieId || null,
        uniteBase,
        prixReference: parseMontant(prixVente),
        seuilAlerte: suivreStock ? lireSeuil(seuil) : null,
        // D57 : le suivi part avec la création, une seule écriture ; non
        // suivi, le serveur demande le droit de régler le suivi.
        suivreStock,
      });
      setNom(""); setCategorieId(""); setUniteBase("pièce"); setPrixVente(""); setSuivreStock(true); setSeuil("");
      setModalArticle(false);
      await charger();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    } finally {
      setChargementCreer(false);
    }
  }

  function ouvrirModalUnite(a: ArticleComplet) {
    setUEdition(null);
    setULibelle(""); setUFacteur(""); setUPrix(""); setUCodeBarre("");
    setModalUnite(a);
  }

  function ouvrirModalEdition(a: ArticleComplet, u: Unite) {
    setUEdition(u);
    setULibelle(u.libelle);
    setUFacteur(String(u.facteur));
    setUPrix(String(u.prix_reference));
    setUCodeBarre(u.code_barre ?? "");
    setModalUnite(a);
  }

  async function handleAjouterUnite() {
    if (!modalUnite || !uLibelle.trim() || !uFacteur || !uPrix) return;
    const facteur = parseFloat(uFacteur.replace(",", "."));
    if (!(facteur > 0)) {
      await message("Le facteur doit être supérieur à zéro.",
        { title: "Facteur invalide", kind: "error" });
      return;
    }
    setUEnCours(true);
    try {
      if (uEdition) {
        await invoke("modifier_unite_vente", {
          uniteId: uEdition.id,
          libelle: uLibelle.trim(),
          // Le serveur refuse de changer le facteur de l'unité de base.
          facteur: uEdition.facteur === 1 ? null : facteur,
          prixReference: parseMontant(uPrix),
          codeBarre: uCodeBarre.trim() || null,
        });
        setModalUnite(null);
        await charger();
      } else {
        const r = await invoke<{ id: string; alerte: string | null }>(
          "ajouter_unite_vente", {
            articleId: modalUnite.id,
            libelle: uLibelle.trim(),
            facteur,
            prixReference: parseMontant(uPrix),
            codeBarre: uCodeBarre.trim() || null,
          });
        setModalUnite(null);
        await charger();
        // Avertissement, pas un refus : les remises de gros sont réelles.
        if (r?.alerte) {
          await message(r.alerte, { title: "Prix à vérifier", kind: "warning" });
        }
      }
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    } finally {
      setUEnCours(false);
    }
  }

  async function handleDesactiverUnite(u: Unite) {
    try {
      await invoke("desactiver_unite_vente", { uniteId: u.id });
      await charger();
    } catch (e) {
      await message(`${e}`, { title: "Impossible", kind: "error" });
    }
  }

  if (chargement) return (
    <div className="flex justify-center py-8">
      <Loader2 className="h-5 w-5 animate-spin text-muted-foreground" />
    </div>
  );

  return (
    <div className="space-y-3">
      <div className="flex items-center justify-between">
        <p className="text-sm text-muted-foreground">{articles.length} articles</p>
        <Button size="sm" onClick={() => setModalArticle(true)}>
          <Plus className="h-4 w-4 mr-1" /> Nouvel article
        </Button>
      </div>

      <div className="space-y-1">
        {articles.map(a => (
          <div key={a.id} className="border border-border rounded-lg overflow-hidden">
            <button
              onClick={() => setExpandeId(expandeId === a.id ? null : a.id)}
              className="w-full flex items-center justify-between px-4 py-2.5
                         hover:bg-muted/40 transition-colors text-left">
              <div className="flex items-center gap-2">
                {expandeId === a.id
                  ? <ChevronDown className="h-3.5 w-3.5 text-muted-foreground" />
                  : <ChevronRight className="h-3.5 w-3.5 text-muted-foreground" />
                }
                <div>
                  <p className="text-sm font-medium">{a.nom}</p>
                  <p className="text-xs text-muted-foreground">
                    {a.unite_base}{a.gere_en_stock === false ? " · stock non suivi" : ""}
                  </p>
                </div>
              </div>
              <Badge variant="secondary" className="text-xs">
                {a.unites.length} unité{a.unites.length > 1 ? "s" : ""}
              </Badge>
            </button>

            {expandeId === a.id && (
              <div className="border-t border-border bg-muted/20 px-4 py-3 space-y-1">
                <SuiviStockArticle article={a} onChange={charger} />
                <SeuilArticle key={`${a.id}-${a.seuil_alerte ?? ""}`} article={a} onChange={charger} />
                {a.unites.map(u => (
                  <div key={u.id}
                    className="flex items-center justify-between text-sm py-1 border-b border-border last:border-0">
                    <div>
                      <span className="text-muted-foreground">{u.libelle}</span>
                      <span className="text-xs text-muted-foreground ml-2">
                        × {u.facteur} {a.unite_base}
                      </span>
                      {u.facteur === 1 && (
                        <Badge variant="outline" className="ml-2 text-[10px] py-0">
                          base
                        </Badge>
                      )}
                      {u.code_barre && (
                        <span className="block text-[10px] text-muted-foreground
                                         font-mono mt-0.5">
                          <Barcode className="h-2.5 w-2.5 inline mr-1" />
                          {u.code_barre}
                        </span>
                      )}
                    </div>
                    <div className="flex items-center gap-2">
                      <span className="font-medium">{fmt(u.prix_reference)}</span>
                      <button
                        onClick={() => ouvrirModalEdition(a, u)}
                        title="Modifier"
                        className="text-muted-foreground hover:text-foreground
                                   transition-colors">
                        <Pencil className="h-3.5 w-3.5" />
                      </button>
                      {/* L'unité de base porte le stock et les états :
                          le serveur refuse de la désactiver, autant ne
                          pas proposer le bouton. */}
                      {u.facteur !== 1 && (
                        <button
                          onClick={() => handleDesactiverUnite(u)}
                          title="Retirer ce conditionnement"
                          className="text-muted-foreground hover:text-destructive transition-colors">
                          <XCircle className="h-3.5 w-3.5" />
                        </button>
                      )}
                    </div>
                  </div>
                ))}
                <Button size="sm" variant="outline" className="mt-2 h-7 text-xs"
                  onClick={() => ouvrirModalUnite(a)}>
                  <Plus className="h-3 w-3 mr-1" /> Conditionnement
                </Button>
              </div>
            )}
          </div>
        ))}
      </div>

      <Dialog open={!!modalUnite} onOpenChange={o => !o && setModalUnite(null)}>
        <DialogContent className="max-w-sm">
          <DialogHeader>
            <DialogTitle>
              {uEdition ? "Modifier" : "Conditionnement"} — {modalUnite?.nom}
            </DialogTitle>
          </DialogHeader>
          <div className="space-y-3 pt-2">
            <div>
              <Label>Nom du conditionnement *</Label>
              <Input value={uLibelle} onChange={e => setULibelle(e.target.value)}
                placeholder="carton, sac 25kg, palette…" autoFocus className="mt-1" />
            </div>
            <div className="grid grid-cols-2 gap-2">
              {/* Facteur figé sur l'unité de base : le serveur refuse de
                  le changer, les états de stock la cherchent par
                  facteur = 1. */}
              <div>
                <Label>Combien de {modalUnite?.unite_base} *</Label>
                <Input value={uFacteur} onChange={e => setUFacteur(e.target.value)}
                  type="number" step="any" min="0" placeholder="12"
                  disabled={uEdition?.facteur === 1}
                  className="mt-1" />
              </div>
              <div>
                <Label>Prix de vente (F) *</Label>
                <MoneyInput value={uPrix} onChange={setUPrix}
                  placeholder="0" className="mt-1" />
              </div>
            </div>

            <div>
              <Label>Code-barres (optionnel)</Label>
              <Input value={uCodeBarre} onChange={e => setUCodeBarre(e.target.value)}
                placeholder="EAN du conditionnement"
                className="mt-1 font-mono text-sm" />
              <p className="text-xs text-muted-foreground mt-1">
                Le carton a souvent son propre code, différent de celui
                de l'unité. Scanné, il vend directement ce conditionnement.
              </p>
            </div>

            {/* Rendre l'incohérence visible AVANT de valider : le
                serveur avertit après coup, c'est trop tard au comptoir. */}
            {(() => {
              const f = parseFloat(uFacteur.replace(",", "."));
              const base = modalUnite?.unites.find(u => u.facteur === 1);
              if (!base || !(f > 0)) return null;
              const attendu = base.prix_reference * f;
              const saisi = parseMontant(uPrix) || 0;
              const ecart = saisi > 0 ? Math.abs(saisi - attendu) / attendu : 0;
              return (
                <p className={`text-xs ${ecart > 0.3
                  ? "text-orange-800 font-medium" : "text-muted-foreground"}`}>
                  {f} × {fmt(base.prix_reference)} = {fmt(attendu)}
                  {saisi > 0 && ecart > 0.3 && " — écart important, à vérifier"}
                </p>
              );
            })()}

            <p className="text-xs text-muted-foreground">
              Le nombre s'exprime toujours en {modalUnite?.unite_base}, jamais
              par rapport à un autre conditionnement.
            </p>

            <div className="flex gap-2 pt-1">
              <Button variant="outline" className="flex-1"
                onClick={() => setModalUnite(null)}>Annuler</Button>
              <Button className="flex-1" onClick={handleAjouterUnite}
                disabled={uEnCours || !uLibelle.trim() || !uFacteur || !uPrix}>
                {uEnCours
                  ? <Loader2 className="h-4 w-4 animate-spin" />
                  : uEdition ? "Enregistrer" : "Ajouter"}
              </Button>
            </div>
          </div>
        </DialogContent>
      </Dialog>

      <Dialog open={modalArticle} onOpenChange={setModalArticle}>
        <DialogContent className="max-w-sm">
          <DialogHeader><DialogTitle>Nouvel article</DialogTitle></DialogHeader>
          <div className="space-y-3 pt-2">
            <div>
              <Label>Nom *</Label>
              <Input value={nom} onChange={e => setNom(e.target.value)}
                placeholder="Nom de l'article" autoFocus className="mt-1" />
            </div>
            <div className="grid grid-cols-2 gap-2">
              <div>
                <Label>Unité de base</Label>
                {/* Même liste que le POS et les Achats. Les cinq valeurs
                    codées ici ("unite", "metre" sans accent) divergeaient
                    de celles créées ailleurs : deux orthographes pour la
                    même unité sur deux articles. */}
                <div className="mt-1">
                  <SelectUnite valeur={uniteBase} onChange={setUniteBase} />
                </div>
              </div>
              <div>
                <Label>Prix de vente (F)</Label>
                <MoneyInput value={prixVente} onChange={setPrixVente}
                  placeholder="0" className="mt-1" />
              </div>
            </div>
            {/* D57 : décocher sort l'article des écrans de stock (D36) ;
                comme changer la case ensuite, il y faut le droit de
                régler le suivi. Le serveur le juge aussi. */}
            <label className="flex items-center gap-2 text-sm">
              <input type="checkbox" checked={suivreStock} disabled={!peutReglerSuivi}
                onChange={e => setSuivreStock(e.target.checked)} />
              Suivre le stock
              <span className="text-xs text-muted-foreground">
                {peutReglerSuivi
                  ? "(décocher pour un sachet, un service, du vrac qu'on ne compte pas)"
                  : "(décocher demande le droit « Modifier les paramètres » : demandez au patron)"}
              </span>
            </label>
            {suivreStock && (
              <ChampSeuil id="seuil-nouvel-article" valeur={seuil} onChange={setSeuil} unite={uniteBase} />
            )}
            <div>
              <Label>Catégorie</Label>
              <Select value={categorieId}
                onValueChange={v => { if (v) setCategorieId(v === "aucune" ? "" : v); }}>
                <SelectTrigger className="mt-1">
                  <SelectValue placeholder="Aucune">
                    {categories.find(c => c.id === categorieId)?.nom ?? "Aucune"}
                  </SelectValue>
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="aucune">Aucune</SelectItem>
                  {categories.map(c => (
                    <SelectItem key={c.id} value={c.id}>{c.nom}</SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            <div className="flex gap-2 pt-1">
              <Button variant="outline" onClick={() => setModalArticle(false)} className="flex-1">
                Annuler
              </Button>
              <Button
                onClick={handleCreerArticle}
                disabled={!nom.trim() || !prixVente || chargementCreer}
                className="flex-1">
                {chargementCreer
                  ? <Loader2 className="h-4 w-4 animate-spin" />
                  : "Créer"
                }
              </Button>
            </div>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}

// =====================================================================
//  Onglet : Catégories
// =====================================================================

function OngletCategories() {
  const [categories, setCategories] = useState<Categorie[]>([]);
  const [chargement, setChargement] = useState(true);
  const [nom, setNom] = useState("");
  const [chargementCreer, setChargementCreer] = useState(false);

  async function charger() {
    setChargement(true);
    try {
      const data = await invoke<Categorie[]>("lire_categories");
      setCategories(data);
    } catch (e) {
      console.error("Erreur catégories :", e);
    } finally {
      setChargement(false);
    }
  }

  useEffect(() => { charger(); }, []);

  async function handleCreer() {
    if (!nom.trim()) return;
    setChargementCreer(true);
    try {
      await invoke("creer_categorie", { nom: nom.trim() });
      setNom("");
      await charger();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    } finally {
      setChargementCreer(false);
    }
  }

  if (chargement) return (
    <div className="flex justify-center py-8">
      <Loader2 className="h-5 w-5 animate-spin text-muted-foreground" />
    </div>
  );

  return (
    <div className="space-y-4 max-w-md">
      <div className="flex gap-2">
        <Input value={nom} onChange={e => setNom(e.target.value)}
          placeholder="Nouvelle catégorie" autoFocus
          onKeyDown={e => e.key === "Enter" && handleCreer()} />
        <Button onClick={handleCreer} disabled={!nom.trim() || chargementCreer}>
          {chargementCreer
            ? <Loader2 className="h-4 w-4 animate-spin" />
            : <Plus className="h-4 w-4" />
          }
        </Button>
      </div>
      <div className="space-y-1">
        {categories.length === 0 ? (
          <p className="text-sm text-muted-foreground text-center py-4">Aucune catégorie</p>
        ) : (
          categories.map(c => (
            <div key={c.id}
              className="flex items-center justify-between px-3 py-2
                         border border-border rounded-md">
              <span className="text-sm">{c.nom}</span>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

// =====================================================================
//  Page Paramètres
// =====================================================================

export function Parametres({ ongletInitial }: { ongletInitial?: string } = {}) {
  const simplifie = useSimplifie();
  const onglets = ONGLETS.filter(o => peut(o.droit) && !(simplifie && ONGLETS_RETIRES.includes(o.key)));
  const [onglet, setOnglet] = useState(
    ongletInitial && onglets.some(o => o.key === ongletInitial) ? ongletInitial : (onglets[0]?.key ?? ""),
  );
  // Arriver par la palette sur un autre onglet alors qu'on est deja ici.
  useEffect(() => {
    if (ongletInitial && onglets.some(o => o.key === ongletInitial)) setOnglet(ongletInitial);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ongletInitial]);

  // Aucun onglet : dire POURQUOI, pas seulement « non ».
  //
  // « Votre role ne donne acces a aucun reglage » est vrai et inutile :
  // il envoie demander a quelqu'un alors que le probleme peut etre une
  // session perimee, et il ne donne rien a verifier. Un patron qui a
  // tous les droits en base lisait ce message sans aucun moyen de
  // comprendre. On affiche donc ce que l'ecran a REELLEMENT recu.
  if (onglets.length === 0) {
    const u = UTILISATEUR_ACTIF;
    return (
      <div className="flex-1 overflow-auto p-6">
        <h1 className="text-2xl font-semibold mb-6">Paramètres</h1>
        <p className="text-sm text-muted-foreground">
          Aucun réglage n'est accessible avec les droits reçus.
        </p>
        <div className="mt-4 rounded border bg-muted/40 p-3 text-xs font-mono">
          <div>utilisateur : {u?.nom ?? "—"}</div>
          <div>rôle : {u?.role ?? "—"}</div>
          <div>permissions reçues : {u?.permissions?.length ?? 0}</div>
        </div>
        <p className="mt-4 text-sm text-muted-foreground">
          {(u?.permissions?.length ?? 0) === 0
            ? "Aucune permission n'a été reçue à la connexion. Se déconnecter puis se reconnecter : une session ouverte par une version plus ancienne n'en portait pas."
            : "Demandez au responsable de la boutique d'ouvrir les réglages nécessaires."}
        </p>
      </div>
    );
  }

  return (
    <div className="flex-1 overflow-auto p-6">
      <h1 className="text-2xl font-semibold mb-6">Paramètres</h1>

      {/* Onglets */}
      <div className="flex gap-1 mb-6 border-b border-border flex-wrap">
        {onglets.map(o => {
          const Icone = o.icone;
          return (
            <button key={o.key}
              onClick={() => setOnglet(o.key)}
              className={`
                flex items-center gap-2 px-4 py-2 text-sm font-medium
                border-b-2 transition-colors
                ${onglet === o.key
                  ? "border-primary text-primary"
                  : "border-transparent text-muted-foreground hover:text-foreground"
                }
              `}>
              <Icone className="h-4 w-4" />
              {o.label}
            </button>
          );
        })}
      </div>

      {/* Contenu */}
      {onglet === "societe"       && <ParametresSociete />}
      {onglet === "documents"     && <OngletDocuments />}
      {onglet === "depots"        && <OngletDepots />}
      {onglet === "codesbarres"   && <OngletCodesBarres />}
      {onglet === "importexport"  && <OngletImportExport />}
      {onglet === "articles"      && <OngletArticles />}
      {onglet === "categories"    && <OngletCategories />}
      {onglet === "ventes"        && <OngletVentes />}
      {onglet === "utilisateurs"  && <OngletUtilisateurs />}
      {onglet === "roles"         && <OngletRoles />}
      {onglet === "sauvegarde"    && <OngletSauvegarde />}
      {onglet === "horloge"       && <OngletHorloge />}
      {onglet === "reseau"        && <OngletReseau />}
      {onglet === "menu"          && <OngletMenu />}
      {onglet === "dossiers"      && <OngletDossiers />}
      {onglet === "comptabilite"  && <OngletComptabilite />}
      {onglet === "tva"           && <OngletTVA />}
      {onglet === "dettes"        && <OngletDettes />}
      {onglet === "irrecouvrable" && <OngletIrrecouvrable />}
      {onglet === "avoirs"        && <OngletAvoirs />}
    </div>
  );
}