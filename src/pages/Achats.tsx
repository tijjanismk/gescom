import { useState, useRef, useEffect } from "react";
import {
  Plus, Trash2, ShoppingBag, Search,
  Loader2, Truck, PackagePlus, X, Info
} from "lucide-react";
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
import type {
  CreerFournisseurResultat, EnregistrerAchatResultat,
} from "@/lib/types-api";
import { cn } from "@/lib/utils";
import { peut } from "@/lib/droits";
import { appeler as invoke } from "@/lib/pont";
import { reponsePerdue } from "@/lib/reponse";
import { lireLigne, lireQuantite } from "@/lib/saisie";
import { EchecLecture } from "@/components/EchecLecture";
import { ChampSeuil, lireSeuil } from "@/components/ChampSeuil";
import { avecHomonymeConfirme } from "@/lib/homonyme";
import { SelectUnite } from "@/components/SelectUnite";
import { MoneyInput, parseMontant } from "@/components/MoneyInput";

// =====================================================================
//  Types
// =====================================================================

interface Fournisseur {
  id: string;
  nom: string;
  telephone?: string;
  /** Le « Fournisseur divers » des achats sans fournisseur : comptant seulement. */
  est_generique?: boolean;
}

interface UniteVente {
  id: string;
  libelle: string;
  facteur: number;
  prix_reference: number;
}

interface ArticleAchat {
  id: string;
  nom: string;
  unite_base: string;
  stock: number;
  unites: UniteVente[];
  /** D36 : `false` = stock non suivi. Il s'achète comme les autres ; son
   *  entrée s'écrit sans se voir dans l'écran Stock (C.8). */
  gere_en_stock?: boolean;
}

/** D36 (C.8) : un article dont on ne suit pas le stock. */
function nonSuivi(a: { gere_en_stock?: boolean }): boolean {
  return a.gere_en_stock === false;
}

interface LignePanierAchat {
  id: string;
  article: ArticleAchat;
  unite: UniteVente;
  quantite: number;
  prix_achat: number; // prix d'achat unitaire (unité de base)
  montant: number;
}

// =====================================================================
//  Utilitaires
// =====================================================================

function formaterMontant(n: number): string {
  return new Intl.NumberFormat("fr-ML").format(n) + " F";
}

function genId(): string {
  return Math.random().toString(36).slice(2);
}

// =====================================================================
//  Modal : Nouveau fournisseur rapide
// =====================================================================

function ModalNouveauFournisseur({
  ouvert, onFermer, onCreer,
}: {
  ouvert: boolean;
  onFermer: () => void;
  onCreer: (f: Fournisseur) => void;
}) {
  const [nom, setNom] = useState("");
  const [telephone, setTelephone] = useState("");
  const [chargement, setChargement] = useState(false);

  async function handleCreer() {
    if (!nom.trim()) return;
    setChargement(true);
    try {
      // creer_fournisseur renvoie un OBJET {id, nom}, pas une chaine.
      // L'annotation <string> le masquait : fournisseur.id valait alors
      // {id, nom} et Tauri refusait l'appel ("expected a string").
      const res = await avecHomonymeConfirme(forcer => invoke<CreerFournisseurResultat>("creer_fournisseur", {
        nom: nom.trim(),
        telephone: telephone.trim() || null,
        nif: null,
        adresse: null,
        email: null,
        estVoisin: false,
        forcer,
      }));
      if (!res) return;
      onCreer({ id: res.id, nom: nom.trim(), telephone: telephone.trim() || undefined });
      setNom(""); setTelephone("");
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    } finally {
      setChargement(false);
    }
  }

  return (
    <Dialog open={ouvert} onOpenChange={onFermer}>
      <DialogContent className="max-w-sm">
        <DialogHeader><DialogTitle>Nouveau fournisseur</DialogTitle></DialogHeader>
        <div className="space-y-3 pt-2">
          <div>
            <Label>Nom *</Label>
            <Input value={nom} onChange={e => setNom(e.target.value)}
              placeholder="Nom du fournisseur" autoFocus
              onKeyDown={e => e.key === "Enter" && handleCreer()} />
          </div>
          <div>
            <Label>Téléphone</Label>
            <Input value={telephone} onChange={e => setTelephone(e.target.value)}
              placeholder="76 00 00 00" />
          </div>
          <div className="flex gap-2 pt-1">
            <Button variant="outline" onClick={onFermer} className="flex-1">Annuler</Button>
            <Button onClick={handleCreer} disabled={!nom.trim() || chargement} className="flex-1">
              {chargement ? <Loader2 className="h-4 w-4 animate-spin" /> : "Créer"}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

/** Les moyens de payer un achat, au comptant comme en acompte. */
const MOYENS_ACHAT: Record<string, string> = {
  especes: "Espèces", orange_money: "Orange Money", moov_money: "Moov Money",
};
/** D'où sort l'argent : le tiroir, ou le compte du téléphone. */
const sortie = (moyen: string) => moyen === "especes"
  ? "le montant réglé sort du tiroir"
  : `le montant réglé sort du compte ${MOYENS_ACHAT[moyen]}, pas du tiroir`;

// =====================================================================
//  Modal : Confirmation achat
// =====================================================================

function ModalConfirmationAchat({
  ouvert, total, modeReglement, acompte, moyen, fournisseur,
  chargement, onFermer, onConfirmer,
}: {
  ouvert: boolean;
  total: number;
  modeReglement: "comptant" | "credit";
  acompte: number; // 0 si comptant ou pas d'acompte saisi
  moyen: string;
  fournisseur: Fournisseur | null;
  chargement: boolean;
  onFermer: () => void;
  onConfirmer: () => void;
}) {
  const regle = modeReglement === "comptant" ? total : acompte;
  const reste = Math.max(total - regle, 0);
  return (
    <Dialog open={ouvert} onOpenChange={onFermer}>
      <DialogContent className="max-w-sm">
        <DialogHeader><DialogTitle>Confirmation d'achat</DialogTitle></DialogHeader>
        <div className="space-y-4 pt-2">

          {/* Fournisseur */}
          <div className="flex items-center gap-2 pb-2 border-b border-border">
            <Truck className="h-4 w-4 text-muted-foreground" />
            <div>
              <p className="text-sm font-medium">{fournisseur?.nom ?? "Fournisseur divers"}</p>
              {!fournisseur && (
                <p className="text-xs text-muted-foreground">Sans fournisseur : payé comptant</p>
              )}
              {fournisseur?.telephone && (
                <p className="text-xs text-muted-foreground">{fournisseur.telephone}</p>
              )}
            </div>
          </div>

          {/* Résumé financier */}
          <div className="space-y-2">
            <div className="flex justify-between text-sm">
              <span className="text-muted-foreground">Total achat</span>
              <span className="font-semibold">{formaterMontant(total)}</span>
            </div>

            <div className="flex justify-between text-sm">
              <span className="text-muted-foreground">Mode</span>
              <Badge variant={modeReglement === "comptant" ? "default" : "outline"}>
                {modeReglement === "comptant" ? "Comptant" : "À crédit"}
              </Badge>
            </div>

            {regle > 0 && (
              <div className="flex justify-between text-sm">
                <span className="text-muted-foreground">
                  {modeReglement === "comptant" ? "Réglé" : "Acompte réglé"} en {MOYENS_ACHAT[moyen]}
                </span>
                <span className="font-medium text-green-600">{formaterMontant(regle)}</span>
              </div>
            )}

            {reste > 0 && (
              <div className="flex justify-between text-sm">
                <span className="text-muted-foreground">Reste dû</span>
                <span className="font-medium text-red-600">{formaterMontant(reste)}</span>
              </div>
            )}

            {/* Le montant réglé ci-dessus sort réellement de la caisse. */}
            <div className="bg-muted rounded-md px-3 py-2 text-xs text-muted-foreground mt-2
                            flex items-start gap-1.5">
              <Info className="h-3.5 w-3.5 shrink-0 mt-0.5" />
              <span>{regle > 0
                ? `Le stock est mis à jour et ${sortie(moyen)}.`
                : "Cet achat met à jour le stock. Aucun règlement immédiat."}</span>
            </div>
          </div>

          <div className="flex gap-2">
            <Button variant="outline" onClick={onFermer} disabled={chargement} className="flex-1">
              Annuler
            </Button>
            <Button onClick={onConfirmer} disabled={chargement} className="flex-1">
              {chargement ? <Loader2 className="h-4 w-4 animate-spin" /> : "Confirmer"}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

// =====================================================================
//  Page principale : Achats
// =====================================================================

export function Achats() {
  // Données depuis Tauri
  const [tousFournisseurs, setTousFournisseurs] = useState<Fournisseur[]>([]);
  const [tousArticles, setTousArticles] = useState<ArticleAchat[]>([]);
  const [chargementInitial, setChargementInitial] = useState(true);
  const [erreur, setErreur] = useState<string | null>(null);

  // Fournisseur
  const [fournisseur, setFournisseur] = useState<Fournisseur | null>(null);
  const [rechercheFournisseur, setRechercheFournisseur] = useState("");
  const [fournisseursFiltres, setFournisseursFiltres] = useState<Fournisseur[]>([]);
  const [modalNouveauFournisseur, setModalNouveauFournisseur] = useState(false);

  // Article
  const [rechercheArticle, setRechercheArticle] = useState("");
  // Création rapide : le fournisseur livre un article absent du
  // catalogue. Le saisir ici évite d'interrompre la réception pour
  // aller dans Paramètres — c'est là qu'on perd les lignes.
  const [modalNouvelArticle, setModalNouvelArticle] = useState(false);
  const [naNom, setNaNom] = useState("");
  const [naUnite, setNaUnite] = useState("");
  // D45 : le seuil d'alerte, connu a la reception ; vide = celui du dossier.
  const [naSeuil, setNaSeuil] = useState("");
  const [naEnCours, setNaEnCours] = useState(false);
  const [articlesFiltres, setArticlesFiltres] = useState<ArticleAchat[]>([]);
  const [articleSelectionne, setArticleSelectionne] = useState<ArticleAchat | null>(null);
  const [uniteSelectionnee, setUniteSelectionnee] = useState<UniteVente | null>(null);
  const [quantite, setQuantite] = useState("1");
  const [prixAchat, setPrixAchat] = useState("");

  // Panier
  const [panier, setPanier] = useState<LignePanierAchat[]>([]);
  const [modeReglement, setModeReglement] = useState<"comptant" | "credit">("comptant");
  // La date de la RECEPTION, quand le cahier se recopie apres coup.
  // Vide = aujourd'hui. Reservee a qui peut antidater — le serveur
  // refuse de toute facon, l'ecran ne propose pas ce qu'il refuserait.
  const [dateReception, setDateReception] = useState("");
  const peutAntidater = peut("pieces:antidater");
  // N'a de sens que si modeReglement === "credit" — ignoré côté serveur sinon.
  const [acompte, setAcompte] = useState("");
  const [moyen, setMoyen] = useState("especes");

  // Modal
  const [modalConfirmation, setModalConfirmation] = useState(false);
  const [chargementAchat, setChargementAchat] = useState(false);

  const inputArticleRef = useRef<HTMLInputElement>(null);
  const total = panier.reduce((sum, l) => sum + l.montant, 0);
  // Sans fournisseur (ou le « Fournisseur divers ») : comptant seulement.
  // On ne doit rien à personne — le serveur le refuse de toute façon.
  const creditPossible = !!fournisseur && !fournisseur.est_generique;

  // ---- Chargement initial ----
  // Rend l'erreur au lieu de la jeter : relire après un achat n'est pas
  // l'achat (E1), et un échec se voit (E9).
  async function charger(): Promise<string | null> {
    let echec: string | null = null;
    try {
      const [fournisseurs, articles] = await Promise.all([
        invoke<Fournisseur[]>("lire_fournisseurs"),
        invoke<ArticleAchat[]>("lire_articles_avec_unites"),
      ]);
      setTousFournisseurs(fournisseurs);
      setTousArticles(articles);
    } catch (e) {
      console.error("Erreur chargement achats :", e);
      echec = String(e);
    }
    setErreur(echec);
    setChargementInitial(false);
    return echec;
  }
  useEffect(() => { charger(); }, []);

  if (chargementInitial) {
    return (
      <div className="flex-1 flex items-center justify-center">
        <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
      </div>
    );
  }

  // ---- Fournisseur ----
  function handleRechercheFournisseur(val: string) {
    setRechercheFournisseur(val);
    if (val.length < 1) { setFournisseursFiltres([]); return; }
    setFournisseursFiltres(
      tousFournisseurs.filter(f =>
        f.nom.toLowerCase().includes(val.toLowerCase()) ||
        (f.telephone && f.telephone.includes(val))
      )
    );
  }

  function selectionnerFournisseur(f: Fournisseur) {
    setFournisseur(f);
    if (f.est_generique) { setModeReglement("comptant"); setAcompte(""); }
    setRechercheFournisseur("");
    setFournisseursFiltres([]);
    inputArticleRef.current?.focus();
  }

  // ---- Article ----
  function handleRechercheArticle(val: string) {
    setRechercheArticle(val);
    if (val.length < 1) { setArticlesFiltres([]); return; }
    setArticlesFiltres(
      tousArticles.filter(a => a.nom.toLowerCase().includes(val.toLowerCase()))
    );
  }

  function ouvrirNouvelArticle() {
    setNaNom(rechercheArticle.trim());
    setNaUnite("");
    setNaSeuil("");
    setModalNouvelArticle(true);
  }

  async function handleCreerArticle() {
    if (!naNom.trim() || !naUnite.trim()) return;
    setNaEnCours(true);
    const nom = naNom.trim();
    try {
      // Le prix de VENTE reste à 0 : à l'achat on ne le connaît pas
      // encore. Le prix d'achat saisi juste après alimente
      // `dernier_prix_achat` via enregistrer_achat.
      await invoke("creer_article_rapide", {
        nom: naNom.trim(),
        uniteBase: naUnite.trim(),
        prixReference: 0,
        prixAchat: null,
        seuilAlerte: lireSeuil(naSeuil),
      });
    } catch (e) {
      setNaEnCours(false);
      await message(`${e}`, {
        title: reponsePerdue(e) ? "Article peut-être créé" : "Création impossible", kind: "error" });
      return;
    }
    setModalNouvelArticle(false);
    try {
      const articles = await invoke<ArticleAchat[]>("lire_articles_avec_unites");
      setTousArticles(articles);
      const cree = articles.find(a => a.nom.toLowerCase() === nom.toLowerCase());
      if (cree) selectionnerArticle(cree);
    } catch (e) {
      setErreur(String(e));
    } finally {
      setNaEnCours(false);
    }
  }

  function selectionnerArticle(article: ArticleAchat) {
    setArticleSelectionne(article);
    setUniteSelectionnee(article.unites[0]);
    setPrixAchat(""); // prix d'achat vide — à saisir
    setQuantite("1");
    setRechercheArticle("");
    setArticlesFiltres([]);
  }

  function handleUniteChange(uniteId: string) {
    const unite = articleSelectionne?.unites.find(u => u.id === uniteId);
    if (unite) {
      setUniteSelectionnee(unite);
      setPrixAchat("");
    }
  }

  // ---- Panier ----
  // L'aperçu et le panier lisent la même ligne (E10).
  const saisie = lireLigne(quantite, prixAchat);
  const qteSaisie = lireQuantite(quantite);

  function ajouterAuPanier() {
    if (!articleSelectionne || !uniteSelectionnee || !saisie.ok) return;

    setPanier(prev => [...prev, {
      id: genId(),
      article: articleSelectionne,
      unite: uniteSelectionnee,
      quantite: saisie.quantite,
      prix_achat: saisie.prix,
      montant: saisie.montant,
    }]);

    setArticleSelectionne(null);
    setUniteSelectionnee(null);
    setQuantite("1");
    setPrixAchat("");
    inputArticleRef.current?.focus();
  }

  function supprimerDuPanier(id: string) {
    setPanier(prev => prev.filter(l => l.id !== id));
  }

  function viderPanier() {
    setPanier([]);
    setFournisseur(null);
    setModeReglement("comptant");
    setAcompte("");
    setMoyen("especes");
    setDateReception("");
  }

  // ---- Confirmation achat ----
  async function handleConfirmerAchat() {
    setChargementAchat(true);
    let res: EnregistrerAchatResultat;
    try {
      // Un seul appel : stock + mouvements + facture fournisseur,
      // le tout dans une transaction unique cote Rust.
      res = await invoke<EnregistrerAchatResultat>(
        "enregistrer_achat", {
          fournisseurId: fournisseur?.id ?? null,
          depotId: null, // dépôt par défaut résolu côté Rust
          modeReglement,
          // Le moyen choisi, au comptant comme pour un acompte (D71) :
          // un achat payé par téléphone ne vide pas le tiroir. Ignoré si
          // aucun règlement immédiat.
          modePaiement: moyen,
          // Ignoré côté serveur si modeReglement !== "credit".
          acompte: modeReglement === "credit"
            ? (parseMontant(acompte) || null)
            : null,
          note: null,
          dateReception: dateReception || null,
          lignes: panier.map(l => ({
            article_id:     l.article.id,
            unite_vente_id: l.unite.id,
            quantite:       l.quantite,
            facteur:        l.unite.facteur,
            prix_achat:     l.prix_achat,
          })),
        }
      );

    } catch (e) {
      setModalConfirmation(false);
      setChargementAchat(false);
      await message(
        reponsePerdue(e)
          ? `${e}\n\nL'achat est peut-être déjà enregistré : regarder les pièces du fournisseur avant de recommencer.`
          : `Erreur : ${e}`,
        { title: reponsePerdue(e) ? "Réponse perdue" : "Erreur", kind: "error" });
      return;
    }

    // L'achat est écrit : plus rien ne dit qu'il a échoué (E1). Les
    // fournisseurs se relisent aussi : le premier achat sans fournisseur a
    // pu créer « Fournisseur divers ».
    setModalConfirmation(false);
    viderPanier();
    await charger();
    setChargementAchat(false);
    await message(
      res.numero
        ? `Achat enregistré — facture ${res.numero}`
        : "Achat enregistré — stock mis à jour",
      { title: "Succès", kind: "info" },
    );
  }

  return (
    <div className="flex-1 flex flex-col overflow-hidden">

      {erreur && (
        <EchecLecture quoi="Les articles et les fournisseurs" erreur={erreur}
          onReessayer={charger} className="m-3 shrink-0" />
      )}

      {/* En-tête */}
      <div className="flex items-center justify-between px-4 h-12 border-b border-border bg-card shrink-0">
        <h1 className="font-semibold text-sm">Nouvel achat</h1>
        <div className="flex items-center gap-2">
          <Button size="sm"
            variant={modeReglement === "comptant" ? "default" : "outline"}
            onClick={() => { setModeReglement("comptant"); setAcompte(""); }}>
            Comptant
          </Button>
          <Button size="sm"
            variant={modeReglement === "credit" ? "default" : "outline"}
            disabled={!creditPossible}
            title={creditPossible ? undefined : "Choisir le fournisseur pour acheter à crédit"}
            onClick={() => setModeReglement("credit")}>
            À crédit
          </Button>
        </div>
      </div>

      <div className="flex-1 flex overflow-hidden">

        {/* ── Colonne gauche ── */}
        <div className="w-1/2 flex flex-col p-4 gap-4 border-r border-border overflow-auto">

          {/* Fournisseur */}
          <div>
            <div className="flex items-center justify-between mb-1">
              <Label className="flex items-center gap-1">
                <Truck className="h-3 w-3" /> Fournisseur
              </Label>
              <button onClick={() => setModalNouveauFournisseur(true)}
                className="text-xs text-primary hover:underline flex items-center gap-0.5">
                <Plus className="h-3 w-3" /> Nouveau
              </button>
            </div>

            {fournisseur ? (
              <div className="flex items-center gap-2 mb-1">
                <Badge variant="secondary" className="text-xs">{fournisseur.nom}</Badge>
                <button onClick={() => { setFournisseur(null); setModeReglement("comptant"); setAcompte(""); }}
                  className="text-xs text-muted-foreground hover:text-foreground">
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            ) : (
              <p className="text-xs text-muted-foreground mb-1">
                Aucun fournisseur : l'achat se paie comptant et se note chez
                « Fournisseur divers ». Pour acheter à crédit, choisir le fournisseur.
              </p>
            )}

            <div className="relative">
              <Search className="absolute left-2.5 top-2.5 h-3.5 w-3.5 text-muted-foreground" />
              <Input value={rechercheFournisseur}
                onChange={e => handleRechercheFournisseur(e.target.value)}
                placeholder="Rechercher un fournisseur..."
                className="pl-8 h-8 text-sm" />
              {fournisseursFiltres.length > 0 && (
                <div className="absolute z-10 w-full mt-1 bg-card border border-border rounded-md shadow-md">
                  {fournisseursFiltres.map(f => (
                    <button key={f.id} onClick={() => selectionnerFournisseur(f)}
                      className="w-full text-left px-3 py-1.5 text-sm hover:bg-accent transition-colors">
                      <span className="font-medium">{f.nom}</span>
                      {f.telephone && (
                        <span className="text-muted-foreground ml-2 text-xs">{f.telephone}</span>
                      )}
                    </button>
                  ))}
                </div>
              )}
            </div>
          </div>

          {/* Article */}
          <div>
            <div className="flex items-center justify-between mb-1">
              <Label className="flex items-center gap-1">
                <ShoppingBag className="h-3 w-3" /> Article reçu
              </Label>
            </div>

            <div className="relative">
              <Search className="absolute left-2.5 top-2.5 h-3.5 w-3.5 text-muted-foreground" />
              <Input ref={inputArticleRef} value={rechercheArticle}
                onChange={e => handleRechercheArticle(e.target.value)}
                placeholder="Rechercher un article..."
                className="pl-8 h-8 text-sm" />
              {rechercheArticle.trim().length > 0 && (
                <div className="absolute z-10 w-full mt-1 bg-card border border-border rounded-md shadow-md">
                  {articlesFiltres.map(a => (
                    <button key={a.id} onClick={() => selectionnerArticle(a)}
                      className="w-full text-left px-3 py-1.5 text-sm hover:bg-accent transition-colors">
                      <div className="flex items-center justify-between">
                        <span className="font-medium">{a.nom}</span>
                        {nonSuivi(a) ? (
                          <span className="text-xs text-amber-700 dark:text-amber-400">
                            stock non suivi
                          </span>
                        ) : (
                          <span className="text-xs text-muted-foreground">
                            Stock : {a.stock % 1 === 0 ? a.stock : a.stock.toFixed(2)} {a.unite_base}
                          </span>
                        )}
                      </div>
                    </button>
                  ))}
                  {/* Toujours proposé, même quand la recherche trouve :
                      « Sucre » existe peut-être déjà en 50kg alors qu'on
                      reçoit du 1kg. */}
                  <button onClick={ouvrirNouvelArticle}
                    className="w-full text-left px-3 py-2 text-sm border-t border-border
                               hover:bg-accent transition-colors flex items-center gap-2
                               text-primary">
                    <PackagePlus className="h-3.5 w-3.5 shrink-0" />
                    Créer « {rechercheArticle.trim()} »
                  </button>
                </div>
              )}
            </div>
          </div>

          {/* Formulaire article sélectionné */}
          {articleSelectionne && (
            <div className="border border-border rounded-lg p-3 bg-muted/30 space-y-3">
              <div className="flex items-center justify-between">
                <p className="font-medium text-sm">{articleSelectionne.nom}</p>
                {nonSuivi(articleSelectionne) ? (
                  <Badge variant="outline" className="text-xs border-amber-500 text-amber-700 dark:text-amber-400">
                    Stock non suivi
                  </Badge>
                ) : (
                  <Badge variant="secondary" className="text-xs">
                    Stock actuel : {articleSelectionne.stock % 1 === 0
                      ? articleSelectionne.stock
                      : articleSelectionne.stock.toFixed(2)
                    } {articleSelectionne.unite_base}
                  </Badge>
                )}
              </div>
              {/* D36 (C.8) : il s'achète, se paie et se trace comme les
                  autres ; seul son stock ne se suit pas. Le dire ici
                  évite de le chercher en vain dans l'écran Stock. */}
              {nonSuivi(articleSelectionne) && (
                <p className="text-xs text-muted-foreground">
                  Cet article ne suit pas son stock : l'achat s'enregistre
                  (facture, paiement, historique), mais n'apparaîtra pas dans
                  l'écran Stock. Pour le suivre : Paramètres → Articles.
                </p>
              )}

              {/* Toujours affiché : avec les conditionnements, masquer le
                  choix quand il n'y a qu'une unité faisait vendre un carton
                  au prix d'une pièce sans que personne ne le voie. */}
              {articleSelectionne.unites.length >= 1 && (
                <div>
                  <Label className="text-xs">Unité reçue</Label>
                  <Select
                    value={uniteSelectionnee?.id ?? ""}
                    onValueChange={v => { if (v) handleUniteChange(v); }}
                  >
                    <SelectTrigger className="h-8 text-sm mt-0.5">
                      <SelectValue>
                        {uniteSelectionnee?.libelle ?? "Choisir"}
                      </SelectValue>
                    </SelectTrigger>
                    <SelectContent>
                      {articleSelectionne.unites.map(u => (
                        <SelectItem key={u.id} value={u.id}>
                          {u.libelle} (× {u.facteur} {articleSelectionne.unite_base})
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                </div>
              )}

              <div className="grid grid-cols-2 gap-2">
                <div>
                  <Label className="text-xs">Quantité reçue</Label>
                  <Input type="number" step="any" value={quantite}
                    onChange={e => setQuantite(e.target.value)}
                    className="h-8 text-sm mt-0.5" autoFocus
                    onKeyDown={e => e.key === "Enter" && ajouterAuPanier()} />
                </div>
                <div>
                  <Label className="text-xs">
                    Prix d'achat (F/{uniteSelectionnee?.libelle ?? articleSelectionne.unite_base}) *
                  </Label>
                  <MoneyInput value={prixAchat} onChange={setPrixAchat}
                    placeholder="Prix unitaire"
                    className="h-8 mt-0.5"
                    onKeyDown={e => e.key === "Enter" && ajouterAuPanier()} />
                </div>
              </div>

              {/* Stock après entrée — sans objet pour un article non suivi */}
              {qteSaisie !== null && uniteSelectionnee && !nonSuivi(articleSelectionne) && (
                <p className="text-xs text-green-600">
                  Stock après : {(
                    articleSelectionne.stock +
                    qteSaisie * uniteSelectionnee.facteur
                  ).toFixed(articleSelectionne.unite_base === "kg" || articleSelectionne.unite_base === "litre" ? 2 : 0)} {articleSelectionne.unite_base}
                </p>
              )}

              <div className="flex items-center justify-between">
                <span className="text-xs text-muted-foreground">
                  {saisie.ok ? `Montant : ${formaterMontant(saisie.montant)}` : saisie.motif}
                </span>
                <Button
                  size="sm"
                  onClick={ajouterAuPanier}
                  disabled={!saisie.ok}
                >
                  Ajouter →
                </Button>
              </div>
            </div>
          )}
        </div>

        {/* ── Colonne droite : panier achat ── */}
        <div className="w-1/2 flex flex-col p-4">

          {/* Fournisseur en haut */}
          <div className="flex items-center gap-2 pb-3 mb-3 border-b border-border">
            <div className="w-7 h-7 rounded-full bg-primary/10 flex items-center justify-center shrink-0">
              <Truck className="h-3.5 w-3.5 text-primary" />
            </div>
            <div className="min-w-0">
              <p className="text-sm font-medium truncate">
                {fournisseur?.nom ?? "Fournisseur divers"}
              </p>
              {fournisseur?.telephone && (
                <p className="text-xs text-muted-foreground">{fournisseur.telephone}</p>
              )}
            </div>
            <Badge variant="outline" className="ml-auto text-xs shrink-0">
              {modeReglement === "comptant" ? "Comptant" : "À crédit"}
            </Badge>
          </div>

          <div className="flex items-center justify-between mb-2">
            <span className="text-sm font-medium">
              Réception ({panier.length} article{panier.length > 1 ? "s" : ""})
            </span>
            {panier.length > 0 && (
              <button onClick={viderPanier}
                className="text-xs text-muted-foreground hover:text-destructive transition-colors">
                Vider
              </button>
            )}
          </div>

          {/* Lignes */}
          <div className="flex-1 overflow-auto space-y-1 min-h-0">
            {panier.length === 0 ? (
              <div className="flex flex-col items-center justify-center h-full text-muted-foreground">
                <ShoppingBag className="h-8 w-8 mb-2 opacity-30" />
                <p className="text-sm">Aucun article ajouté</p>
              </div>
            ) : (
              panier.map(ligne => (
                <div key={ligne.id}
                  className="flex items-center justify-between py-2 px-3 rounded-md bg-muted/40 group">
                  <div className="flex-1 min-w-0">
                    <p className="text-sm font-medium truncate">
                      {ligne.article.nom}
                      {nonSuivi(ligne.article) && (
                        <span className="ml-1.5 text-[10px] font-normal text-amber-700 dark:text-amber-400">
                          non suivi
                        </span>
                      )}
                    </p>
                    <p className="text-xs text-muted-foreground">
                      {ligne.quantite} {ligne.unite.libelle} ×{" "}
                      {formaterMontant(ligne.prix_achat)}
                    </p>
                  </div>
                  <div className="flex items-center gap-2 ml-2">
                    <span className="text-sm font-semibold">{formaterMontant(ligne.montant)}</span>
                    <button onClick={() => supprimerDuPanier(ligne.id)}
                      className={cn(
                        "opacity-0 group-hover:opacity-100 transition-opacity",
                        "text-muted-foreground hover:text-destructive"
                      )}>
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>

          {/* Avec quoi on paie : tout au comptant, l'acompte à crédit */}
          <div className="border-t border-border pt-3 mt-3 space-y-1.5">
            <div className="flex items-center gap-2">
              {modeReglement === "credit" && (
                <div className="flex-1">
                  <Label className="text-xs text-muted-foreground">Acompte (optionnel)</Label>
                  <MoneyInput value={acompte} onChange={setAcompte}
                    placeholder="0" className="h-8 mt-0.5" />
                </div>
              )}
              <div className="flex-1">
                <Label htmlFor="moyen-achat" className="text-xs text-muted-foreground">Payé en</Label>
                <Select value={moyen} onValueChange={v => { if (v) setMoyen(v); }}>
                  <SelectTrigger id="moyen-achat" className="h-8 text-sm mt-0.5 w-full">
                    <SelectValue>{MOYENS_ACHAT[moyen]}</SelectValue>
                  </SelectTrigger>
                  <SelectContent>
                    {Object.entries(MOYENS_ACHAT).map(([v, nom]) => (
                      <SelectItem key={v} value={v}>{nom}</SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
            </div>
          </div>

          {/* Total + bouton */}
          <div className="border-t border-border pt-3 space-y-2">
            <div className="flex items-center justify-between">
              <span className="font-medium">Total achat</span>
              <span className="text-xl font-bold">{formaterMontant(total)}</span>
            </div>

            <p className="text-xs text-muted-foreground text-center">
              {modeReglement === "comptant"
                ? `Stock mis à jour ; ${sortie(moyen)}`
                : parseMontant(acompte) > 0
                  ? `Stock mis à jour ; ${sortie(moyen)}, le reste est dû`
                  : "Stock mis à jour — aucun règlement immédiat, dette conservée"}
            </p>

            {/* La date de l'AFFAIRE, juste avant d'enregistrer. Vide =
                aujourd'hui. Reservee a qui peut antidater. */}
            {peutAntidater && (
              <div className={cn(
                "flex items-center gap-2 rounded-md border px-3 py-2",
                dateReception ? "border-amber-600" : "border-border",
              )}>
                <Label className="text-xs text-muted-foreground whitespace-nowrap">
                  Réception du
                </Label>
                <Input type="date" value={dateReception}
                  max={new Date().toISOString().slice(0, 10)}
                  onChange={e => setDateReception(e.target.value)}
                  className="h-8 flex-1 text-xs" />
                {dateReception ? (
                  <button type="button" className="text-[11px] text-amber-800 underline"
                    onClick={() => setDateReception("")} title="Revenir a aujourd'hui">
                    aujourd'hui
                  </button>
                ) : (
                  <span className="text-[11px] text-muted-foreground">aujourd'hui</span>
                )}
              </div>
            )}
            {dateReception && (
              <p className="text-[11px] text-amber-800 -mt-1">
                La facture fournisseur sera datée du {dateReception.split("-").reverse().join("/")} ;
                le stock entre et l'argent sort aujourd'hui.
              </p>
            )}

            <Button className="w-full" size="lg"
              disabled={panier.length === 0 || chargementAchat}
              onClick={() => setModalConfirmation(true)}>
              {chargementAchat
                ? <Loader2 className="h-4 w-4 animate-spin" />
                : "Enregistrer la réception →"
              }
            </Button>
          </div>
        </div>
      </div>

      {/* Modals */}
      <ModalNouveauFournisseur
        ouvert={modalNouveauFournisseur}
        onFermer={() => setModalNouveauFournisseur(false)}
        onCreer={f => {
          setTousFournisseurs(prev => [...prev, f]);
          setFournisseur(f);
          setModalNouveauFournisseur(false);
        }}
      />

      <Dialog open={modalNouvelArticle}
        onOpenChange={o => !o && setModalNouvelArticle(false)}>
        <DialogContent className="max-w-sm">
          <DialogHeader><DialogTitle>Nouvel article</DialogTitle></DialogHeader>
          <div className="space-y-3 pt-2">
            <div>
              <Label>Nom *</Label>
              <Input value={naNom} onChange={e => setNaNom(e.target.value)}
                placeholder="Ciment CPA 45" autoFocus className="mt-1" />
            </div>
            <div>
              <Label>Unité de base *</Label>
              <div className="mt-1">
                <SelectUnite valeur={naUnite} onChange={setNaUnite}
                  onEnter={handleCreerArticle} />
              </div>
              {/* D39 : les conditionnements se déclarent ensuite, avec un
                  facteur exprimé dans cette unité. Partir du carton
                  rendrait la vente au détail impossible sans fraction. */}
              <p className="text-xs text-muted-foreground mt-1">
                La plus petite unité que vous vendez. Un carton de 12 se
                déclare après, dans Paramètres.
              </p>
            </div>
            <ChampSeuil id="seuil-achat" valeur={naSeuil} onChange={setNaSeuil}
              unite={naUnite.trim() || undefined} />
            <p className="text-xs text-muted-foreground">
              Le prix de vente reste à définir dans Paramètres — ici on
              n'enregistre que ce qui entre en stock.
            </p>
            <div className="flex gap-2 pt-1">
              <Button variant="outline" className="flex-1"
                onClick={() => setModalNouvelArticle(false)}>Annuler</Button>
              <Button className="flex-1" onClick={handleCreerArticle}
                disabled={naEnCours || !naNom.trim() || !naUnite.trim()}>
                {naEnCours
                  ? <Loader2 className="h-4 w-4 animate-spin" />
                  : "Créer et continuer"}
              </Button>
            </div>
          </div>
        </DialogContent>
      </Dialog>

      <ModalConfirmationAchat
        ouvert={modalConfirmation}
        total={total}
        modeReglement={modeReglement}
        acompte={modeReglement === "credit" ? parseMontant(acompte) : 0}
        moyen={moyen}
        fournisseur={fournisseur}
        chargement={chargementAchat}
        onFermer={() => setModalConfirmation(false)}
        onConfirmer={handleConfirmerAchat}
      />
    </div>
  );
}