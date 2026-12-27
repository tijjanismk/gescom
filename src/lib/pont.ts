// lib/pont.ts — le seul endroit qui sait OÙ tourne le code métier.
//
// ## Pourquoi ce fichier existe
//
// Le v1 appelait `invoke("creer_vente", …)` depuis 40 fichiers. Le pont
// Tauri résolvait ce nom vers une fonction Rust du même processus. En
// v2, le même appel doit pouvoir partir sur le réseau vers un serveur —
// sans que les 325 appels changent d'une ligne.
//
// D'où la forme retenue : `appeler` a exactement la signature de
// `invoke`, et les écrans l'importent sous ce nom. Un poste caisse et
// un monoposte exécutent donc le même code d'interface. Deux chemins
// d'appel distincts auraient signifié deux comportements à tester, et
// c'est toujours celui qu'on teste le moins qui casse en clientèle.
//
// ## Ce que le pont ne fait pas
//
// Il ne met rien en cache et ne rejoue rien. Un appel qui échoue
// échoue — le commerçant le voit et recommence. Une file d'attente
// hors-ligne rejouerait des ventes dans un ordre que le stock ne
// suivrait plus ; c'est le genre de confort qui produit des chiffres
// faux sans jamais afficher d'erreur.

import { invoke as invokeTauri } from "@tauri-apps/api/core";
import { erreurServeur, REPONSE_COUPEE, serveurInjoignable } from "@/lib/reponse";

// Doit rester égal à `VERSION_PROTOCOLE` dans src-tauri/noyau/src/lib.rs.
export const VERSION_PROTOCOLE = 1;

const CLE_RESEAU = "gescom_reseau";

/**
 * Sommes-nous dans la coque Tauri, ou dans un navigateur nu ?
 *
 * Dans un navigateur — `npm run dev` ouvert dans Chrome — il n'y a NI
 * base locale NI commandes Rust : seul le serveur peut répondre. Le
 * mode monoposte n'y a donc aucun sens, et laisser `appeler` tomber sur
 * `invokeTauri` produirait sur chaque écran une erreur qui ne dit pas
 * ce qui manque.
 *
 * Cela sert au développement, et à une chose de plus : **vérifier le
 * chemin réseau sans seconde machine**. Le navigateur joue la caisse,
 * le serveur tourne à côté, et les outils de développement montrent
 * chaque requête.
 */
export function estDansTauri(): boolean {
  return typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window);
}

/**
 * L'adresse du serveur quand on est dans un navigateur.
 *
 * Par ordre : `?serveur=…` dans l'URL, puis ce que le navigateur avait
 * retenu, puis le poste local. Le paramètre d'URL passe devant parce
 * que c'est lui qu'on change pendant un essai.
 */
function serveurDeMiseAuPoint(defaut: string): string {
  try {
    const p = new URLSearchParams(window.location.search).get("serveur");
    if (p && p.trim()) return p.trim();
  } catch {
    // Pas de `location` : contexte de test.
  }
  return defaut && defaut.trim() ? defaut : "127.0.0.1:40000";
}

/**
 * Le rôle du poste (D22/D24, révisés le 25/10/2026) — dans tous les cas
 * la fenêtre ne parle qu'au serveur ; seul change l'endroit où il est :
 *
 * - `monoposte` : ce poste garde la base, son serveur est ici
 *   (127.0.0.1) et la fenêtre le lance s'il ne répond pas ;
 * - `poste` : la caisse d'un autre poste, à l'adresse saisie ;
 * - `a_choisir` : premier démarrage, la fenêtre demande.
 */
export type ModeReseau = "monoposte" | "poste" | "a_choisir";

/** L'adresse du serveur quand ce poste garde la base. */
export const ADRESSE_LOCALE = "127.0.0.1:40000";

export interface EtatReseau {
  mode: ModeReseau;
  /** « 192.168.1.10:40000 », sans schéma. */
  serveur: string;
  /** Nom lisible de ce poste, tel que le serveur l'affichera. */
  posteNom: string;
  /** Empreinte stable, tirée une fois côté Rust. */
  posteEmpreinte: string;
  jeton: string | null;
  /** v3 : le dossier de la session, une fois choisi. */
  dossierId?: string | null;
  dossierSociete?: string | null;
  posteId: string | null;
  utilisateurId: string | null;
  caisseParUtilisateur: boolean;
  /**
   * Gescom Équipe seulement (D55) : d'où vient l'adresse — « equipe »
   * (réglée dans Équipe), « caisse » (celle de la caisse de ce poste) ou
   * « defaut » (cette machine) —, et l'adresse de la caisse du poste,
   * que l'écran de réglage propose de reprendre.
   */
  source?: string;
  serveurCaisse?: string | null;
}

const DEFAUT: EtatReseau = {
  mode: "a_choisir",
  serveur: "",
  posteNom: "",
  posteEmpreinte: "",
  jeton: null,
  posteId: null,
  utilisateurId: null,
  caisseParUtilisateur: false,
};

let etat: EtatReseau = charger();

function charger(): EtatReseau {
  try {
    const brut = localStorage.getItem(CLE_RESEAU);
    if (!brut) return { ...DEFAUT };
    return { ...DEFAUT, ...JSON.parse(brut) };
  } catch {
    // localStorage inaccessible (fenêtre privée, stockage bloqué) : le
    // rôle viendra de poste.json (synchroniserConfig), pas d'ici.
    return { ...DEFAUT };
  }
}

function enregistrer() {
  try {
    localStorage.setItem(CLE_RESEAU, JSON.stringify(etat));
  } catch {
    /* voir charger() */
  }
}

/**
 * Pourquoi `poste.json` ne se lit pas (abîmé par une coupure, retouché à
 * la main), ou `null`. Le miroir du navigateur ne le remplace pas : l'écran
 * le dit et propose de régler le poste à nouveau (revue du 20/11/2026, G9).
 */
let illisible: string | null = null;
const REGLAGE_ILLISIBLE = "REGLAGE_ILLISIBLE : ";

export function reglageIllisible(): string | null {
  return illisible;
}

export function etatReseau(): EtatReseau {
  return { ...etat };
}

/**
 * Aligne le pont sur ce que Rust sait.
 *
 * Le mode et l'adresse vivent dans `poste.json`, à côté des données —
 * pas dans le navigateur. Le `localStorage` n'en est qu'un miroir, et
 * il s'efface : cache vidé, profil WebView2 recréé, et un poste caisse
 * se croirait monoposte. Il ouvrirait alors sa base locale, vide, et le
 * commerçant conclurait que ses données ont disparu.
 *
 * Rust est donc la source, le navigateur la copie. À appeler au
 * démarrage, avant le premier appel de commande.
 */
export async function synchroniserConfig(): Promise<EtatReseau> {
  // Navigateur nu : il n'y a pas de `poste.json` a lire, et pas de base
  // locale a ouvrir. On force le mode reseau, sinon chaque ecran
  // echouerait sur un `invoke` qui n'existe pas.
  if (!estDansTauri()) {
    const serveur = serveurDeMiseAuPoint(etat.serveur);
    const change = etat.mode !== "poste" || serveur !== etat.serveur;
    etat = {
      ...etat,
      mode: "poste",
      serveur,
      posteNom: etat.posteNom || "Navigateur (mise au point)",
      posteEmpreinte: etat.posteEmpreinte || "navigateur-dev",
      ...(change ? { jeton: null, posteId: null, utilisateurId: null } : {}),
    };
    enregistrer();
    console.info(
      `[pont] Hors Tauri : mode poste sur ${serveur}. ` +
      "Changer avec ?serveur=adresse:port",
    );
    return { ...etat };
  }

  try {
    const c = await invokeTauri<{
      mode: string;
      serveur: string;
      poste_nom: string;
      poste_empreinte: string;
      source?: string;
      serveur_caisse?: string | null;
    }>("lire_config_reseau");
    illisible = null;

    const mode: ModeReseau =
      c.mode === "poste" ? "poste" : c.mode === "monoposte" ? "monoposte" : "a_choisir";
    // Ce poste garde la base : son serveur est ici, au port que Rust a
    // retenu dans la plage 40000–40100 (D39 : si 40000 est pris, le
    // suivant libre). Sans réponse lisible, le port par défaut.
    const serveur = mode === "monoposte"
      ? (c.serveur?.startsWith("127.0.0.1:") ? c.serveur : ADRESSE_LOCALE)
      : c.serveur;
    // Le serveur a changé depuis la dernière fois : le jeton qu'on
    // garde a été émis par l'autre, il ne vaut plus rien.
    const change = mode !== etat.mode || serveur !== etat.serveur;
    etat = {
      ...etat,
      mode,
      serveur,
      posteNom: c.poste_nom,
      posteEmpreinte: c.poste_empreinte,
      source: c.source,
      serveurCaisse: c.serveur_caisse ?? null,
      ...(change ? { jeton: null, posteId: null, utilisateurId: null } : {}),
    };
    enregistrer();
  } catch (e) {
    // Pas de pont Tauri (aperçu, test) : on reste sur ce que le
    // navigateur avait. Échouer ici empêcherait l'application de
    // s'ouvrir pour un réglage qui, en monoposte, ne sert à rien. Même
    // chose pour un fichier tenu un instant par un antivirus.
    const texte = String(e);
    illisible = texte.startsWith(REGLAGE_ILLISIBLE) ? texte.slice(REGLAGE_ILLISIBLE.length) : null;
    console.error("Configuration réseau :", e);
  }
  return { ...etat };
}

/**
 * Le serveur est-il configure sur ce poste ?
 *
 * Le client ne sait parler qu'au serveur, quel que soit son rôle : c'est
 * ce qui supprime la classe de pannes ou deux chemins se contredisent —
 * une base locale vide qu'on croit pleine, un ecran qui marche a moitie
 * selon le reglage. La seule question est donc : sait-on OU le joindre ?
 * Ici (`monoposte`, 127.0.0.1), ou a l'adresse saisie (`poste`). Un
 * poste dont le rôle n'est pas encore choisi ne le sait pas.
 */
export function serveurConfigure(): boolean {
  return (etat.mode === "poste" || etat.mode === "monoposte") && Boolean(etat.serveur.trim());
}

/** @deprecated Le client v2 est toujours en reseau. */
export function enReseau(): boolean {
  return serveurConfigure();
}

export function definirServeur(mode: ModeReseau, serveur: string) {
  const neuf = serveur.trim();
  // Changer de serveur invalide le jeton : il a été émis par l'autre.
  // Le comparer AVANT d'écrire, sinon on compare la nouvelle valeur à
  // elle-même et le jeton périmé survit au changement.
  const change = mode !== etat.mode || neuf !== etat.serveur;
  etat = { ...etat, mode, serveur: neuf };
  // Le rôle vient d'être écrit dans un poste.json neuf.
  illisible = null;
  if (change) {
    etat.jeton = null;
    etat.posteId = null;
    etat.utilisateurId = null;
  }
  enregistrer();
}

function racine(): string {
  const a = etat.serveur.replace(/^https?:\/\//, "").replace(/\/+$/, "");
  return `http://${a.includes(":") ? a : `${a}:40000`}`;
}

// =====================================================================
//  L'appel de commande
// =====================================================================

/**
 * Les commandes qui s'exécutent TOUJOURS sur cette machine.
 *
 * Une caisse en réseau envoie tout au serveur — sauf ce qui n'a de sens
 * que devant l'utilisateur :
 *
 * - **imprimer** : c'est la caisse qui a l'imprimante. Le serveur est
 *   un service sans écran ; lui demander d'imprimer ne produirait rien,
 *   ou du papier sur le poste du patron ;
 * - **ouvrir un fichier** avec l'application du système ;
 * - **le réglage réseau lui-même** : il vit dans le `poste.json` de
 *   cette machine. Le demander au serveur serait circulaire — et
 *   `tester_serveur` doit justement pouvoir échouer sans réseau ;
 *   `rechercher_serveurs` cherche le serveur avant de le connaître
 *   (diffusion UDP sur le réseau local, 27/10/2026).
 *
 * Cette liste est **fermée**. Une commande absente part au serveur :
 * c'est le bon défaut, parce que la fenêtre n'a pas de base à elle
 * (lot E, 27/10/2026) — une commande métier ajoutée ici par erreur
 * n'existe pas dans la fenêtre (D69), et le geste échouerait à chaque
 * fois. La même liste est dans `src-tauri/src/lib.rs`.
 */
const LOCALES = new Set([
  "imprimer_piece",
  "imprimer_facture",
  "ouvrir_avec_systeme",
  "lire_config_reseau",
  "definir_config_reseau",
  "tester_serveur",
  "demarrer_serveur_local",
  "rechercher_serveurs",
]);

/**
 * Appelle une commande métier, ici ou sur le serveur.
 *
 * Rejette avec une **chaîne**, jamais avec un `Error` : c'est ce que
 * fait `invoke` de Tauri, et les 40 écrans affichent déjà `String(e)`.
 * Un `Error` y apparaîtrait préfixé de « Error: » sur chaque message
 * métier montré au commerçant.
 */
export async function appeler<T = unknown>(
  commande: string,
  params?: Record<string, unknown>,
): Promise<T> {
  if (LOCALES.has(commande)) {
    // Dans un navigateur, ces commandes-la n'existent pas : elles
    // ouvrent une fenetre, lisent un fichier, parlent au systeme. Le
    // dire franchement vaut mieux qu'une erreur de pont illisible.
    if (!estDansTauri()) {
      throw `« ${commande} » n'est disponible que dans l'application ` +
        "installée, pas dans un navigateur.";
    }
    return invokeTauri<T>(commande, params);
  }

  // Plus de repli sur la base locale. Elle existait pour le monoposte,
  // et un repli silencieux est exactement ce qui faisait ecrire une
  // vente dans une base vide pendant que le commercant croyait vendre.
  if (!serveurConfigure()) {
    throw "Aucun serveur n'est configuré sur ce poste. " +
      "Paramètres → Réseau, puis saisir l'adresse du poste principal.";
  }

  let reponse: Response;
  try {
    reponse = await fetch(`${racine()}/rpc`, {
      method: "POST",
      headers: entetes(),
      body: JSON.stringify({ commande, params: params ?? {} }),
    });
  } catch {
    throw serveurInjoignable(etat.serveur);
  }

  const corps = await reponse.json().catch(() => null);

  if (reponse.status === 401) {
    // La session est tombée : le jeton local ne vaut plus rien, et le
    // garder ferait échouer chaque appel suivant de la même façon sans
    // que l'écran de connexion ne reparaisse jamais.
    oublierSession();
    throw corps?.message ?? "Session expirée — se reconnecter.";
  }
  if (corps && corps.etat === "erreur") throw corps.message;
  if (corps && corps.etat === "ok") return corps.donnee as T;
  if (!reponse.ok) throw erreurServeur(reponse.status);
  // Le serveur répond toujours une enveloppe : rien de lisible, c'est une
  // réponse coupée en route. La rendre comme un résultat vide faisait
  // passer une écriture faite pour une panne de l'écran (E1).
  if (corps === null) throw REPONSE_COUPEE;
  return corps as T;
}

function entetes(): Record<string, string> {
  const h: Record<string, string> = { "Content-Type": "application/json" };
  if (etat.jeton) h["Authorization"] = `Bearer ${etat.jeton}`;
  return h;
}

// =====================================================================
//  Connexion au serveur
// =====================================================================

export interface Identite {
  jeton: string;
  utilisateur_id: string;
  utilisateur_nom: string;
  role: string;
  /** Ce que cette personne a le droit de faire, calculé par le serveur. */
  permissions: string[];
  doit_changer_mdp: boolean;
  poste_id: string;
  expire_le: string;
  caisse_par_utilisateur: boolean;
  /** v3 : le dossier ouvert par la session. `null` : à choisir parmi
   *  `dossiers` (commande `choisir_dossier`) avant toute autre commande. */
  dossier_id?: string | null;
  dossier_societe?: string | null;
  dossiers?: DossierOuvrable[];
}

export interface DossierOuvrable { id: string; code: string; societe: string; }

/** Le dossier ouvert par cette session, pour l'afficher. */
export function dossierCourant(): { id: string; societe: string } | null {
  return etat.dossierId ? { id: etat.dossierId, societe: etat.dossierSociete ?? "" } : null;
}

/** Le dossier ouvert ici vient d'être renommé : la barre suit. */
export function renommerDossierCourant(societe: string): void {
  if (!etat.dossierId) return;
  etat = { ...etat, dossierSociete: societe };
  enregistrer();
}

/**
 * Choisit le dossier d'une session ouverte sans (plusieurs dossiers,
 * aucun mémorisé). Une fois : changer de dossier, c'est se déconnecter.
 */
export async function choisirDossier(
  dossierId: string,
  memoriser: boolean,
): Promise<{ role: string; permissions: string[] }> {
  const r = await appeler<{ dossier_id: string; societe: string; role: string; permissions: string[] }>(
    "choisir_dossier", { dossierId, memoriser });
  etat = { ...etat, dossierId: r.dossier_id, dossierSociete: r.societe };
  enregistrer();
  // v3, C-2 : le rôle et les droits sont ceux de CE dossier.
  return { role: r.role, permissions: r.permissions ?? [] };
}

export async function connecterServeur(
  identifiant: string,
  motDePasse: string,
  posteNom = etat.posteNom,
  posteEmpreinte = etat.posteEmpreinte,
): Promise<Identite> {
  let reponse: Response;
  try {
    reponse = await fetch(`${racine()}/connexion`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        identifiant,
        mot_de_passe: motDePasse,
        poste_nom: posteNom,
        poste_empreinte: posteEmpreinte,
        version_protocole: VERSION_PROTOCOLE,
      }),
    });
  } catch {
    throw `Serveur injoignable (${etat.serveur}).`;
  }

  const corps = await reponse.json().catch(() => null);
  if (!reponse.ok) throw corps?.message ?? `Connexion refusée (${reponse.status}).`;

  const identite = corps as Identite;
  etat = {
    ...etat,
    jeton: identite.jeton,
    posteId: identite.poste_id,
    utilisateurId: identite.utilisateur_id,
    caisseParUtilisateur: identite.caisse_par_utilisateur,
    dossierId: identite.dossier_id ?? null,
    dossierSociete: identite.dossier_societe ?? null,
  };
  enregistrer();
  return identite;
}

/** D73 : « Mot de passe oublié ? » — le code de secours contre un nouveau
 *  mot de passe. Sans session, et sans en ouvrir une. Une réponse perdue
 *  se dit : le changement est peut-être fait. */
export async function reprendreAvecCode(
  identifiant: string, code: string, nouveauMotDePasse: string,
): Promise<{ pseudo: string; nouveau_code: string; cree_le: string }> {
  // Un serveur éteint se dit avant l'envoi : rien n'est parti, rien n'a changé.
  await sante().catch(() => { throw `Serveur injoignable (${etat.serveur}) : rien n'a été changé. Le démarrer, puis recommencer.`; });
  const perdue = `Le serveur (${etat.serveur}) n'a pas répondu jusqu'au bout. Le changement est peut-être fait : `
    + "essayer de se connecter avec le nouveau mot de passe, puis créer un nouveau code dans Gescom, Paramètres → Utilisateurs.";
  let reponse: Response;
  try {
    reponse = await fetch(`${racine()}/secours`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ identifiant, code, nouveau_mot_de_passe: nouveauMotDePasse }),
    });
  } catch {
    throw perdue;
  }
  const corps = await reponse.json().catch(() => null);
  if (reponse.status === 404) throw "Ce serveur Gescom est trop ancien pour le code de secours : le mettre à jour.";
  if (!reponse.ok) throw corps?.message ?? `Refusé (${reponse.status}).`;
  // L'en-tête est arrivé, pas la suite : le geste est fait, le code perdu.
  if (!corps?.nouveau_code) throw perdue;
  return corps;
}

export async function deconnecterServeur() {
  if (etat.jeton) {
    await fetch(`${racine()}/deconnexion`, {
      method: "POST",
      headers: entetes(),
    }).catch(() => undefined);
  }
  oublierSession();
}

/**
 * Prévenus quand la session du serveur tombe.
 *
 * Il y avait DEUX mémoires de « connecté » : celle de l'application
 * (`gescom_session`, 8 h) et le jeton du pont. Elles pouvaient se
 * contredire — un redémarrage du serveur suffit, les jetons vivent dans
 * sa mémoire. L'écran restait alors ouvert, complet, et chaque action
 * répondait « Jeton absent » sans qu'aucun chemin ne ramène à la page
 * de connexion.
 *
 * Le pont est la source : quand il perd son jeton, il le dit, et
 * l'application revient à l'écran de connexion.
 */
type EcouteurSession = () => void;
const ecouteursSession = new Set<EcouteurSession>();

export function surSessionPerdue(cb: EcouteurSession): () => void {
  ecouteursSession.add(cb);
  return () => ecouteursSession.delete(cb);
}

/** Y a-t-il de quoi parler au serveur ? */
export function sessionUtilisable(): boolean {
  return !enReseau() || Boolean(etat.jeton);
}

function oublierSession() {
  const avait = Boolean(etat.jeton);
  etat = { ...etat, jeton: null, posteId: null, utilisateurId: null };
  enregistrer();
  // Seulement si on avait vraiment une session : sans ce garde, une
  // deconnexion volontaire previendrait aussi, et l'application
  // afficherait « session expiree » a quelqu'un qui vient de cliquer
  // sur « Se deconnecter ».
  if (avait) {
    for (const cb of ecouteursSession) cb();
  }
}

export async function sante(adresse?: string): Promise<unknown> {
  const base = adresse
    ? `http://${adresse.replace(/^https?:\/\//, "").replace(/\/+$/, "")}`
    : racine();
  const r = await fetch(`${base}/sante`);
  if (!r.ok) throw `Le serveur répond ${r.status}.`;
  return r.json();
}

// =====================================================================
//  Canal — ce que les autres postes viennent de faire
// =====================================================================

export interface Evenement {
  seq: number;
  genre: string;
  entite: string;
  entite_id?: string;
  poste_id: string;
  horodatage: string;
}

/**
 * Écoute les changements des autres postes.
 *
 * Longue attente : le serveur garde la requête ouverte jusqu'à trente
 * secondes s'il n'a rien à dire. Interroger toutes les deux secondes
 * donnerait le même résultat avec cinquante fois plus de requêtes, et
 * un écran qui clignote pendant une saisie.
 *
 * Retourne la fonction qui arrête l'écoute — à appeler au démontage,
 * sinon chaque changement de page laisse une boucle de plus derrière
 * elle.
 */
export function ecouterCanal(surEvenements: (e: Evenement[]) => void): () => void {
  if (!enReseau()) return () => undefined;

  let vivant = true;
  let depuis = -1;

  (async () => {
    while (vivant) {
      try {
        const url = depuis >= 0 ? `${racine()}/canal?depuis=${depuis}` : `${racine()}/canal`;
        const r = await fetch(url, { headers: entetes() });
        if (!vivant) return;
        if (r.status === 401) {
          oublierSession();
          return;
        }
        const lot = await r.json();
        depuis = lot.seq_max ?? depuis;
        if (lot.evenements?.length) surEvenements(lot.evenements);
      } catch {
        // Réseau coupé : on patiente avant de réessayer, sinon la
        // boucle sature le processeur du poste tant que le câble est
        // débranché.
        await new Promise((r) => setTimeout(r, 5000));
      }
    }
  })();

  return () => {
    vivant = false;
  };
}

// =====================================================================
//  Les erreurs de la fenêtre remontent au serveur (v3, B-2)
// =====================================================================
//
// 61 `console.error` que personne ne voyait : une caisse affichait
// « erreur technique » et le soir il n'en restait rien. `window.onerror`
// et `unhandledrejection` envoient désormais l'erreur au serveur, qui
// l'écrit `[POSTE ]` dans son journal technique avec le nom du poste.
// Le serveur borne (4 Ko, 10 par minute et par poste) ; ici on évite
// seulement de renvoyer dix fois la même erreur de suite, et on
// n'envoie rien sans session. Pas de télémétrie : seulement les erreurs.

let pageCourante = "";
let derniereErreur = { texte: "", quand: 0 };

/** L'écran ouvert, pour que la ligne du journal dise où c'était. */
export function noterPage(page: string) {
  pageCourante = page;
}

export function signalerErreur(genre: "erreur" | "promesse", message: string, pile?: string) {
  if (!enReseau() || !etat.jeton) return;
  const maintenant = Date.now();
  if (message === derniereErreur.texte && maintenant - derniereErreur.quand < 10_000) return;
  derniereErreur = { texte: message, quand: maintenant };
  const corps = JSON.stringify({
    genre,
    page: pageCourante.slice(0, 40),
    message: message.slice(0, 600),
    pile: (pile ?? "").split("\n").slice(0, 8).join("\n").slice(0, 1500),
  });
  // Jamais d'erreur sur l'erreur : un envoi raté ne doit pas relancer
  // `unhandledrejection` et tourner en rond.
  fetch(`${racine()}/journal-poste`, { method: "POST", headers: entetes(), body: corps })
    .catch(() => undefined);
}

let remonteeInstallee = false;

export function installerRemonteeErreurs() {
  if (remonteeInstallee || typeof window === "undefined") return;
  remonteeInstallee = true;
  window.addEventListener("error", (e: ErrorEvent) => {
    const lieu = e.filename ? ` (${e.filename.split("/").pop()}:${e.lineno})` : "";
    signalerErreur("erreur", `${e.message}${lieu}`, e.error?.stack);
  });
  window.addEventListener("unhandledrejection", (e: PromiseRejectionEvent) => {
    const r = e.reason;
    const message = r instanceof Error ? `${r.name}: ${r.message}` : String(r);
    signalerErreur("promesse", message, r instanceof Error ? r.stack : undefined);
  });
}

/** Le poste de cette fenêtre, tel que le serveur l'a inscrit — pour
 *  reconnaître sa propre session dans la liste (C-4). */
export function posteCourant(): string | null {
  return etat.posteId;
}
