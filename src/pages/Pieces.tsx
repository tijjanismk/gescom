import { useState, useEffect, useCallback } from "react";
import { peut, peutUne } from "@/lib/droits";
import { appeler as invoke } from "@/lib/pont";
import { lireMontant, montantIllisible } from "@/lib/montant";
import {
  Plus, Printer, Loader2, Search, X, Wallet, PackageCheck, MoreHorizontal, Eye,
  RotateCcw,
  ArrowRight, FileText, ClipboardList,
  Package, Truck, Receipt, Gift,
  ShoppingBag, CheckCircle2, Copy, Ban, Edit2, History,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Dialog, DialogContent, DialogHeader, DialogTitle,
} from "@/components/ui/dialog";
import {
  Select, SelectContent, SelectItem,
  SelectTrigger, SelectValue,
} from "@/components/ui/select";
import { confirm, message } from "@tauri-apps/plugin-dialog";
import { MoneyInput, parseMontant } from "@/components/MoneyInput";
import { genererImpression, type FormatImpression } from "@/lib/genererPDF";
import { chargerHabillage } from "@/lib/impression";
import { noterImpression, marque, refusImpression } from "@/lib/duplicata";
import { type ReglagesDocuments, genreDePiece, lireReglagesDocuments } from "@/lib/documents";
import { type Colonne, basculer, normaliserColonnes } from "@/lib/colonnes";
import { MenuColonnes, BandeauColonnes, garderPourLeGenre } from "@/components/MenuColonnes";
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem,
  DropdownMenuSeparator, DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ModalRetour, formaterMontant } from "@/components/ModalsRetour";
import type { ArticleAchat, Vente } from "@/components/ModalsRetour";
import {
  FiltresAvances, FILTRES_VIDES, type FiltresState,
} from "@/components/FiltresAvances";
import { ModalNouvellePiece } from "@/components/ModalNouvellePiece";
import { ApercuPiece } from "@/components/ApercuPiece";
import { ModalLivraison } from "@/components/ModalLivraison";
import { ModalAnnulerAchat } from "@/components/ModalAnnulerAchat";
import { CHEQUE_VIDE, ChampsCheque, chequeIncomplet, type SaisieCheque, suivreCheque } from "@/components/ChampsCheque";
import { commandeEncaissement } from "@/lib/encaissement";
import { PIECES_RETIREES, useSimplifie } from "@/lib/edition";
import { UTILISATEUR_ACTIF } from "@/App";
import { useActionsPalette } from "@/lib/palette";

// =====================================================================
//  Types
// =====================================================================

interface Piece {
  id: string; type_piece: string; numero: string; statut: string;
  date_piece: string; date_echeance?: string;
  tiers_nom: string; tiers_code: string; tiers_id: string;
  total_ht: number; total_net: number; total_ttc: number;
  total_paye: number; reste: number;
  remise_globale: number; remise_montant: number;
  note?: string; auteur_nom?: string; piece_origine_id?: string;
  /** Le numéro que le TIERS porte sur sa propre pièce — celui qu'on lui
   *  cite au téléphone. Notre `numero` ne lui dit rien. */
  reference?: string | null;
  /** Axe livraison, indépendant du paiement. Voir livraisons.rs. */
  etat_livraison?: "sans_objet" | "non_livre" | "partiel" | "livre";
  /** La vente derrière la facture est passée en irrécouvrable
   *  (Paramètres → Irrécouvrable) : on n'attend plus cet argent. */
  irrecouvrable?: boolean;
  /** Ce que les retours ont fait de la facture (coeur::pieces::etat_retour).
   *  `montant` = marchandise revenue, `rembourse` = argent sorti du tiroir. */
  retour?: {
    etat: "aucun" | "partiel" | "retourne" | "rembourse"; montant: number; rembourse: number;
    /** Où est partie la valeur revenue (coeur::pieces::ventiler_retour). */
    dette: number; avoir: number; echange: number;
  };
  /** L'argent vraiment encaissé : `total_paye` sans la dette éteinte par
   *  un retour. `total_paye` la garde — elle fait le reste dû. */
  encaisse?: number;
}

/** « Payé » à l'écran : l'argent entré, jamais une dette éteinte par un
 *  retour. La liste fournisseur de la fenêtre n'a pas `encaisse`. */
const encaisse = (p: Piece) => p.encaisse ?? p.total_paye ?? 0;
const eteintParRetour = (p: Piece) => (p.total_paye ?? 0) - encaisse(p);
/** Une facture d'achat dont une part est repartie en avoir : ce qui
 *  manque entre le total, le payé et le reste (D70). Sous 5 F, c'est un
 *  arrondi soldé (D41). Prix masqués : rien à dire. */
const deduitParAvoir = (p: Piece) => {
  if (p.type_piece !== "facture_fournisseur" || p.total_ttc == null || p.reste == null) return 0;
  if (["annule", "brouillon"].includes(p.statut)) return 0;
  const rendu = p.total_ttc - (p.total_paye ?? 0) - p.reste;
  return rendu > 5 ? rendu : 0;
};

// Un retour sur une facture a credit eteint la dette, et la facture
// passe « Payé » sans un franc encaisse. Toute la marchandise revenue :
// « Remboursée » ou « Retournée » PREND LA PLACE du statut, et la ligne
// se grise. Une partie seulement : « Payé » reste, et le petit badge
// « Retour partiel » s'ajoute dessous.
const BADGE_RETOUR: Record<string, { label: string; classe: string }> = {
  partiel:   { label: "Retour partiel", classe: "bg-amber-100 text-amber-900" },
  retourne:  { label: "Retournée",      classe: "bg-slate-200 text-slate-700" },
  rembourse: { label: "Remboursée",     classe: "bg-orange-100 text-orange-900" },
};
const toutRevenu = (p: Piece) =>
  p.retour?.etat === "retourne" || p.retour?.etat === "rembourse";

/** Où est partie la valeur revenue, une ligne par forme : un avoir n'est
 *  pas de l'argent rendu, une dette annulée non plus. */
function formesDuRetour(r: NonNullable<Piece["retour"]>): string[] {
  return [
    r.rembourse > 0 ? `${fmt(r.rembourse)} rendus en argent` : "",
    r.avoir > 0 ? `${fmt(r.avoir)} en avoir` : "",
    r.dette > 0 ? `${fmt(r.dette)} de dette annulée` : "",
    r.echange > 0 ? `${fmt(r.echange)} échangés` : "",
  ].filter(Boolean);
}

function detailRetour(r: NonNullable<Piece["retour"]>): string {
  return [`${fmt(r.montant)} de marchandise revenue`, ...formesDuRetour(r)].join(" · ");
}

// Livraison : information de suivi, sans effet sur le stock ni la
// caisse. `non_livre` n'est pas affiché — tant que rien n'est parti, la
// pièce est dans son état normal et un badge gris sur chaque ligne
// n'apprendrait rien.
// Côté client la marchandise part, côté fournisseur elle arrive : même
// mécanisme, mots opposés. « Livré » sur un bon de commande fournisseur
// ferait lire l'inverse de ce qui s'est passé.
const BADGE_LIVRAISON: Record<string, Record<string, { label: string; classe: string }>> = {
  client: {
    partiel: { label: "Part. livré", classe: "bg-orange-100 text-orange-900" },
    livre:   { label: "Livré",       classe: "bg-green-100 text-green-700" },
  },
  fournisseur: {
    partiel: { label: "Part. reçu",  classe: "bg-orange-100 text-orange-900" },
    livre:   { label: "Reçu",        classe: "bg-green-100 text-green-700" },
  },
};

function badgeLivraison(p: Piece, cote: "client" | "fournisseur") {
  return p.etat_livraison ? BADGE_LIVRAISON[cote][p.etat_livraison] : undefined;
}

// =====================================================================
//  Constantes
// =====================================================================

const TYPES_PILLS_CLIENT = [
  { value: "tous",            label: "Tout",       icone: FileText      },
  { value: "devis",           label: "Devis/Pro",  icone: ClipboardList },
  { value: "commande_client", label: "Commandes",  icone: Package       },
  { value: "bon_livraison",   label: "BL",         icone: Truck         },
  { value: "facture",         label: "Factures",   icone: Receipt       },
  { value: "avoir_client",    label: "Avoirs",     icone: Gift          },
  // Pas un type : les factures qui ont eu un retour (FILTRE_RETOURS).
  { value: "retours",         label: "Retours",    icone: RotateCcw     },
];

/** La pastille « Retours » demande les factures au serveur, puis ne
 *  garde que celles qui ont eu un retour. */
const FILTRE_RETOURS = "retours";
const aEuUnRetour = (p: Piece) => !!p.retour && p.retour.etat !== "aucun";

const TYPES_PILLS_FOURNISSEUR = [
  { value: "tous",                     label: "Tout",       icone: FileText  },
  { value: "bon_commande_fournisseur", label: "Bons cmd.",  icone: Package   },
  { value: "bon_reception",            label: "Réceptions", icone: Truck     },
  { value: "facture_fournisseur",      label: "Factures",   icone: Receipt   },
  { value: "avoir_fournisseur",        label: "Avoirs",     icone: Gift      },
];

const CONVERSIONS_CLIENT: Record<string, { type: string; label: string }> = {
  devis:           { type: "commande_client", label: "→ Commande" },
  proforma:        { type: "commande_client", label: "→ Commande" },
  commande_client: { type: "facture",         label: "→ Facture"  },
  bon_livraison:   { type: "facture",         label: "→ Facture"  },
};

/**
 * Conversion suivante d'une pièce client.
 *
 * Le bon de livraison s'intercale entre la commande et la facture :
 * commande → BL → facture. Quand le suivi de livraison est actif, une
 * commande mène donc au BL, pas directement à la facture — sauter
 * l'étape ferait disparaître le document qui constate le départ de la
 * marchandise.
 *
 * Sans suivi, le raccourci direct est conservé : la marchandise est
 * remise au comptoir, le BL n'aurait rien à constater.
 */
function conversionClient(typePiece: string, suiviLivraison: boolean) {
  if (suiviLivraison && typePiece === "commande_client") {
    return { type: "bon_livraison", label: "→ Livraison" };
  }
  return CONVERSIONS_CLIENT[typePiece];
}

const CONVERSIONS_FOURNISSEUR: Record<string, { type: string; label: string }> = {
  bon_commande_fournisseur: { type: "bon_reception",       label: "→ Réception"        },
  bon_reception:            { type: "facture_fournisseur", label: "→ Facture fourn."   },
};

const LABELS_TYPE: Record<string, string> = {
  devis:                    "Devis",
  proforma:                 "Proforma",
  commande_client:          "Commande",
  bon_livraison:            "Bon livraison",
  facture:                  "Facture",
  avoir_client:             "Avoir client",
  bon_commande_fournisseur: "Bon commande",
  bon_reception:            "Bon réception",
  facture_fournisseur:      "Facture fourn.",
  avoir_fournisseur:        "Avoir fourn.",
};

const COULEURS_STATUT: Record<string, string> = {
  brouillon: "bg-gray-100 text-gray-600",
  emis:      "bg-blue-100 text-blue-700",
  accepte:   "bg-green-100 text-green-700",
  refuse:    "bg-red-100 text-red-600",
  transfere: "bg-purple-100 text-purple-600",
  validee:   "bg-green-100 text-green-800",
  paye:      "bg-green-100 text-green-800",
  annule:    "bg-gray-100 text-gray-400",
};

const LABELS_STATUT: Record<string, string> = {
  brouillon: "Brouillon",
  emis:      "Émis",
  accepte:   "Accepté",
  refuse:    "Refusé",
  transfere: "Transféré",
  validee:   "Validée",
  paye:      "Payé",
  annule:    "Annulé",
};

function fmt(n: number) {
  return new Intl.NumberFormat("fr-ML").format(n) + " F";
}
/** Heure seule — la date est deja dans la colonne. */
function fmtHeure(iso: string) {
  return new Date(iso).toLocaleTimeString("fr-ML", {
    hour: "2-digit", minute: "2-digit",
  });
}
function fmtDate(iso: string) {
  return new Date(iso).toLocaleDateString("fr-ML", {
    day: "2-digit", month: "2-digit", year: "numeric",
  });
}

// =====================================================================
//  Modal : Valider une facture — client ou fournisseur
// =====================================================================
//
// Un seul modal pour les deux côtés : les questions sont exactement les
// mêmes — comptant ou crédit, par quel moyen, avec quel acompte. Seul
// le SENS de l'argent change, et c'est la commande appelée qui le sait.
// En faire deux écrans aurait fait diverger les deux jeux de règles,
// comme cela s'était produit pour le calcul de dette.

function ModalValiderFacture({
  ouvert, piece, onFermer, onValide,
}: {
  ouvert: boolean; piece: Piece | null;
  onFermer: () => void; onValide: () => void;
}) {
  const [modeReglement, setModeReglement] = useState<"comptant"|"credit">("comptant");
  const [modePaiement, setModePaiement] = useState("especes");
  const [acompte, setAcompte] = useState("");
  const [chargement, setChargement] = useState(false);
  const [resultat, setResultat] = useState<any>(null);

  useEffect(() => {
    if (ouvert) {
      setModeReglement("comptant");
      setModePaiement("especes");
      setAcompte("");
      setResultat(null);
    }
  }, [ouvert]);

  async function handleValider() {
    if (!piece) return;
    setChargement(true);
    try {
      const role = UTILISATEUR_ACTIF?.role ?? "employe";
      const res = await invoke<any>(
        piece.type_piece === "facture_fournisseur"
          ? "valider_facture_fournisseur"
          : "valider_facture",
        {
          pieceId: piece.id,
          modeReglement,
          modePaiement,
          acompte: modeReglement === "credit" ? parseMontant(acompte) : null,
          utilisateurRole: role,
        },
      );
      setResultat(res);
      setTimeout(() => { onValide(); }, 1500);
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    } finally { setChargement(false); }
  }

  if (!piece) return null;

  return (
    <Dialog open={ouvert} onOpenChange={onFermer}>
      <DialogContent className="max-w-sm">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <Receipt className="h-4 w-4" />
            {piece?.type_piece === "facture_fournisseur"
              ? "Valider la facture fournisseur"
              : "Valider la facture"}
          </DialogTitle>
        </DialogHeader>
        <div className="space-y-4 pt-2">
          {resultat ? (
            <div className="flex items-center gap-3 p-4 rounded-lg
                            bg-green-50 border border-green-200">
              <CheckCircle2 className="h-6 w-6 text-green-600 shrink-0" />
              <div>
                <p className="text-sm font-medium text-green-800">
                  Vente créée — {resultat.numero_facture}
                </p>
                <p className="text-xs text-green-600">
                  {fmt(resultat.total_net)} ·{" "}
                  {resultat.statut_vente === "payee" ? "Payée"
                    : resultat.statut_vente === "partiellement_payee"
                      ? "Acompte reçu — créance ouverte"
                      : "Créance ouverte"}
                </p>
              </div>
            </div>
          ) : (
            <>
              <div className="bg-muted rounded-md px-3 py-2.5 space-y-1">
                <div className="flex justify-between text-sm">
                  <span className="text-muted-foreground">{piece.numero}</span>
                  <span className="font-semibold">{fmt(piece.total_net)}</span>
                </div>
                <div className="flex justify-between text-xs text-muted-foreground">
                  <span>{piece.tiers_nom}</span>
                  <span>{fmtDate(piece.date_piece)}</span>
                </div>
              </div>

              <div>
                <Label className="text-xs mb-1.5 block">Règlement</Label>
                <div className="flex gap-2">
                  {(["comptant","credit"] as const).map(m => (
                    <Button key={m} size="sm" className="flex-1"
                      variant={modeReglement === m ? "default" : "outline"}
                      onClick={() => setModeReglement(m)}>
                      {m === "comptant" ? "Comptant" : "Crédit"}
                    </Button>
                  ))}
                </div>
              </div>

              <div>
                <Label className="text-xs mb-1.5 block">
                  {modeReglement === "comptant" ? "Mode paiement" : "Mode acompte"}
                </Label>
                <Select value={modePaiement}
                  onValueChange={v => { if (v) setModePaiement(v); }}>
                  <SelectTrigger className="h-8 text-sm"><SelectValue /></SelectTrigger>
                  <SelectContent>
                    <SelectItem value="especes">Espèces</SelectItem>
                    <SelectItem value="orange_money">Orange Money</SelectItem>
                    <SelectItem value="moov_money">Moov Money</SelectItem>
                    <SelectItem value="cheque">Chèque</SelectItem>
                  </SelectContent>
                </Select>
              </div>

              {modeReglement === "credit" && (
                <div>
                  <Label className="text-xs mb-1.5 block">Acompte (optionnel)</Label>
                  <MoneyInput value={acompte} onChange={setAcompte}
                    placeholder="0" className="h-8" />
                </div>
              )}

              <div className="flex gap-2">
                <Button variant="outline" onClick={onFermer}
                  disabled={chargement} className="flex-1">Annuler</Button>
                <Button onClick={handleValider}
                  disabled={chargement} className="flex-1">
                  {chargement
                    ? <Loader2 className="h-4 w-4 animate-spin" />
                    : piece.type_piece === "facture_fournisseur"
                      ? "Valider → Dette"
                      : "Valider → Vente"}
                </Button>
              </div>
            </>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}

// =====================================================================
//  Modal : Encaisser sur une facture émise
// =====================================================================
//
//  Sur une facture 'emis' on ne pouvait rien faire depuis cet ecran :
//  ni encaisser, ni solder. Il fallait passer par la fiche client, ou
//  par l'ecran Fournisseurs. C'est le geste le plus frequent, il doit
//  etre a portee de main.
//
//  Client     -> regler_creance (vente liee, alimente la caisse)
//  Fournisseur -> regler_dette_fournisseur (impute sur cette facture)

function ModalEncaisser({
  ouvert, piece, cote, onFermer, onRegle,
}: {
  ouvert: boolean;
  piece: Piece | null;
  cote: "client" | "fournisseur";
  onFermer: () => void;
  onRegle: () => void;
}) {
  const [montant, setMontant] = useState("");
  const [mode, setMode] = useState("especes");
  const [chargement, setChargement] = useState(false);
  // D72 : le chèque d'un client se suit, numéro et banque.
  const [cheque, setCheque] = useState<SaisieCheque>(CHEQUE_VIDE);
  const suivi = useSimplifie() && cote === "client" && mode === "cheque";

  useEffect(() => {
    if (ouvert && piece) {
      setMontant(String(piece.reste ?? 0));
      setMode("especes");
      setCheque(CHEQUE_VIDE);
    }
  }, [ouvert, piece]);

  async function handleRegler() {
    if (!piece) return;
    const val = parseMontant(montant);
    if (val <= 0) return;
    setChargement(true);
    try {
      if (cote === "client") {
        // La vente liee porte la creance ; la regler fait aussi passer
        // la piece a 'paye' quand elle est soldee. La commande suit le
        // droit de la personne (D71) : un caissier encaisse aussi.
        const venteId = await invoke<string | null>("lire_vente_de_piece", {
          pieceId: piece.id,
        });
        if (!venteId) {
          throw new Error(
            "Cette facture est encore en brouillon : aucune vente n'a été " +
            "créée, il n'y a donc rien à encaisser.\n\n" +
            "Valider la facture d'abord (bouton « Valider »). La validation " +
            "crée la vente, sort le stock et permet de saisir un acompte."
          );
        }
        await invoke(commandeEncaissement(peut) ?? "enregistrer_paiement", {
          venteId, montant: val, mode,
          utilisateurRole: UTILISATEUR_ACTIF?.role ?? "employe",
        });
        if (suivi) {
          const avis = await suivreCheque(venteId, Math.min(val, piece.reste ?? val), piece.tiers_nom, cheque);
          if (avis) await message(avis, { title: "Chèque non suivi", kind: "warning" });
        }
      } else {
        await invoke("regler_dette_fournisseur", {
          fournisseurId: piece.tiers_id,
          montant: val, mode, note: `Règlement ${piece.numero}`,
          pieceId: piece.id,
        });
      }
      onRegle();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    } finally {
      setChargement(false);
    }
  }

  if (!piece) return null;

  return (
    <Dialog open={ouvert} onOpenChange={onFermer}>
      <DialogContent style={{ width: "420px", maxWidth: "92vw" }}>
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <Wallet className="h-4 w-4" />
            Encaisser — {piece.numero}
          </DialogTitle>
        </DialogHeader>
        <div className="space-y-4 pt-2">
          <div className="bg-muted rounded-lg p-3 space-y-1 text-sm">
            <div className="flex justify-between">
              <span className="text-muted-foreground">Total TTC</span>
              <span>{fmt(piece.total_ttc)}</span>
            </div>
            <div className="flex justify-between text-green-700">
              <span>Déjà payé</span><span>{fmt(encaisse(piece))}</span>
            </div>
            {eteintParRetour(piece) > 0 && (
              <div className="flex justify-between text-muted-foreground">
                <span>Éteint par un retour</span><span>{fmt(eteintParRetour(piece))}</span>
              </div>
            )}
            {deduitParAvoir(piece) > 0 && (
              <div className="flex justify-between text-muted-foreground">
                <span>Déduit par avoir</span><span>−{fmt(deduitParAvoir(piece))}</span>
              </div>
            )}
            <div className="flex justify-between font-bold border-t
                            border-border pt-1">
              <span>Reste dû</span><span>{fmt(piece.reste ?? 0)}</span>
            </div>
          </div>
          <div>
            <Label className="text-xs mb-1.5 block">Montant reçu (F)</Label>
            <MoneyInput value={montant} onChange={setMontant}
              placeholder="0" autoFocus />
          </div>
          <div>
            <Label className="text-xs mb-1.5 block">Moyen</Label>
            <select value={mode} onChange={e => setMode(e.target.value)}
              className="w-full h-9 px-2 text-sm border border-border
                         rounded-md bg-background">
              <option value="especes">Espèces</option>
              <option value="orange_money">Orange Money</option>
              <option value="moov_money">Moov Money</option>
              <option value="cheque">Chèque</option>
            </select>
          </div>
          {suivi && <ChampsCheque valeur={cheque} onChange={setCheque} />}
          <div className="flex gap-2">
            <Button variant="outline" onClick={onFermer} className="flex-1">
              Annuler
            </Button>
            <Button onClick={handleRegler}
              disabled={chargement || !montant || (suivi && chequeIncomplet(cheque))} className="flex-1">
              {chargement
                ? <Loader2 className="h-4 w-4 animate-spin" />
                : "Encaisser"}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

// =====================================================================
//  Modal : Modifier une pièce (note, échéance et LIGNES)
// =====================================================================
//
//  L'edition des lignes n'est proposee que sur un brouillon. C'est la
//  garde de coeur::pieces cote Rust : une piece engageante est figee des
//  son emission. Le cas d'usage principal est la conversion
//  commande -> facture, ou une partie de la commande n'est pas livree :
//  on convertit, on retire les lignes concernees, on valide.

interface LigneEdit {
  article_id: string;
  article_nom: string;
  unite_vente_id: string;
  unite_libelle: string;
  quantite: number;
  /** `null` : prix d'achat d'une pièce fournisseur, masqué par le
   *  serveur à qui n'a ni `achats:lire_prix` ni `achats:creer` (C.7). */
  prix_unitaire: number | null;
  remise_pct: number;
  taux_tva: number;
}

function ModalModifierPiece({
  ouvert, piece, onFermer, onModifie,
}: {
  ouvert: boolean; piece: Piece | null;
  onFermer: () => void; onModifie: () => void;
}) {
  const [note, setNote] = useState(piece?.note ?? "");
  const [dateEcheance, setDateEcheance] = useState(piece?.date_echeance ?? "");
  // La date de l'AFFAIRE. On note sur papier et on saisit le soir —
  // parfois le samedi pour la semaine, une coupure suffit. Imposer le
  // jour de la saisie ferait tomber la pièce dans le mauvais mois.
  const [datePiece, setDatePiece] = useState("");
  // La référence du tiers se pose à TOUT moment, même sur une pièce
  // figée : le papier du fournisseur arrive souvent après la
  // marchandise. Elle passe par sa propre commande, pas par
  // `modifier_piece`, que l'immuabilité refuse une fois la pièce émise.
  const [reference, setReference] = useState("");
  const [chargement, setChargement] = useState(false);
  const [lignes, setLignes] = useState<LigneEdit[]>([]);
  const [chargeLignes, setChargeLignes] = useState(false);

  // Brouillon ET emis acceptent la modification des lignes — cote
  // client comme cote fournisseur — SAUF un bon (livraison, reception)
  // emis : la marchandise a bouge avec lui, il est fige (coeur::pieces
  // le refuse de toute facon). Une facture soldee ou validee aussi.
  const estUnBon = piece?.type_piece === "bon_livraison" || piece?.type_piece === "bon_reception";
  const editable = piece?.statut === "brouillon" || (piece?.statut === "emis" && !estUnBon);
  // C.7 : les prix d'une pièce fournisseur arrivent masqués à qui ne
  // peut pas les lire. Ses lignes se lisent, mais ne se renvoient pas :
  // renvoyer un prix inconnu les réécrirait à faux.
  const [prixMasques, setPrixMasques] = useState(false);
  const lignesModifiables = editable && !prixMasques;
  // D58 : les colonnes de la pièce, pas celles du genre. Une pièce qui
  // n'en garde pas (d'avant D58, du comptoir) montre celles de son
  // genre ; rien ne part au serveur tant que le menu n'est pas touché.
  const [reglagesDocs, setReglagesDocs] = useState<ReglagesDocuments | null>(null);
  const [colonnesPiece, setColonnesPiece] = useState<string[] | null>(null);
  const [colonnes, setColonnes] = useState<Colonne[]>(normaliserColonnes(null));
  const [colonnesTouchees, setColonnesTouchees] = useState(false);
  const [garderColonnes, setGarderColonnes] = useState(false);
  const genre = genreDePiece(piece?.type_piece ?? "facture");
  useEffect(() => {
    if (colonnesTouchees) return;
    setColonnes(normaliserColonnes(colonnesPiece ?? reglagesDocs?.genres[genre]?.colonnes));
  }, [colonnesPiece, reglagesDocs, genre, colonnesTouchees]);
  function montrerColonne(c: Colonne, montrer: boolean) {
    setColonnes(prev => basculer(prev, c, montrer));
    setColonnesTouchees(true);
  }

  useEffect(() => {
    if (ouvert && piece) {
      setNote(piece.note ?? "");
      setDateEcheance(piece.date_echeance ?? "");
      setDatePiece((piece.date_piece ?? "").slice(0, 10));
      setReference(piece.reference ?? "");
      setLignes([]);
      setPrixMasques(false);
      setColonnesPiece(null); setColonnesTouchees(false); setGarderColonnes(false);
      lireReglagesDocuments().then(setReglagesDocs).catch(() => setReglagesDocs(null));
      invoke<{ piece: { colonnes?: string[] | null } }>("lire_donnees_piece", { pieceId: piece.id })
        .then(d => setColonnesPiece(d.piece.colonnes ?? null))
        .catch(() => setColonnesPiece(null));
      if (piece.statut === "brouillon" || (piece.statut === "emis" && !estUnBon)) {
        setChargeLignes(true);
        invoke<LigneEdit[]>("lire_lignes_piece", { pieceId: piece.id })
          .then(ls => {
            setLignes(ls);
            setPrixMasques(ls.some(l => l.prix_unitaire == null));
          })
          .catch(console.error)
          .finally(() => setChargeLignes(false));
      }
    }
  }, [ouvert, piece]);

  function retirerLigne(i: number) {
    setLignes(l => l.filter((_, k) => k !== i));
  }
  function changerQuantite(i: number, valeur: string) {
    const q = parseFloat(valeur);
    setLignes(l => l.map((x, k) =>
      k === i ? { ...x, quantite: isNaN(q) ? 0 : q } : x));
  }

  const totalEdit = lignes.reduce(
    (s, l) => s + Math.round((l.prix_unitaire ?? 0) * l.quantite), 0);

  async function handleSauvegarder() {
    if (!piece) return;
    setChargement(true);
    try {
      // lignes: null => le Rust ne touche pas aux lignes existantes.
      // On n'envoie la liste que si on l'a chargee ET modifiee — et
      // jamais avec des prix masqués (C.7).
      const lignesEnvoi = lignesModifiables && lignes.length > 0
        ? lignes
            .filter(l => l.quantite > 0)
            .map(l => ({
              article_id:     l.article_id,
              unite_vente_id: l.unite_vente_id,
              quantite:       l.quantite,
              prix_unitaire:  l.prix_unitaire,
              remise_pct:     l.remise_pct ?? 0,
              taux_tva:       l.taux_tva ?? 0,
            }))
        : null;

      if (lignesModifiables && lignes.length > 0 && lignesEnvoi!.length === 0) {
        await message(
          "Une pièce doit conserver au moins une ligne. " +
          "Pour tout retirer, annulez la pièce.",
          { title: "Modification refusée", kind: "warning" },
        );
        setChargement(false);
        return;
      }

      // La référence d'abord, et à part : elle est légitime sur une
      // pièce figée, là où `modifier_piece` va refuser.
      if (reference.trim() !== (piece.reference ?? "").trim()) {
        await invoke("definir_reference_piece", {
          pieceId: piece.id,
          reference: reference.trim() || null,
        });
      }

      // On garde l'HEURE d'origine : seul le jour se saisit, et deux
      // pièces du même jour doivent rester dans leur ordre.
      const heure = (piece.date_piece ?? "").slice(10) || "T00:00:00";
      const dateEnvoi =
        datePiece && datePiece !== (piece.date_piece ?? "").slice(0, 10)
          ? datePiece + heure
          : null;

      await invoke("modifier_piece", {
        pieceId: piece.id,
        note: note || null,
        dateEcheance: dateEcheance || null,
        remiseGlobale: null,
        lignes: lignesEnvoi,
        datePiece: dateEnvoi,
        // D58 : null = les colonnes de la pièce ne bougent pas.
        colonnes: editable && colonnesTouchees ? colonnes : null,
      });
      const refus = editable && garderColonnes ? await garderPourLeGenre(reglagesDocs, genre, colonnes) : null;
      if (refus) await message(refus, { title: "Colonnes", kind: "warning" });
      onModifie();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    } finally { setChargement(false); }
  }

  if (!piece) return null;

  return (
    <Dialog open={ouvert} onOpenChange={onFermer}>
      {/* D22 : shadcn ignore max-w-* sur DialogContent, d'ou le style
          inline. Meme contournement que ModalNouvellePiece. */}
      <DialogContent
        className="overflow-y-auto"
        style={editable
          ? { width: "92vw", maxWidth: "1100px", maxHeight: "90vh" }
          : { width: "420px", maxWidth: "92vw" }}>
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <Edit2 className="h-4 w-4" /> Modifier la pièce
          </DialogTitle>
        </DialogHeader>
        <div className="space-y-4 pt-2">
          <div className="bg-muted rounded-md px-3 py-2 text-sm">
            <span className="text-muted-foreground">{piece.numero}</span>
            <span className="ml-2 font-medium">{piece.tiers_nom}</span>
          </div>
          {/* D58 : le menu « Colonnes » de la pièce, en haut : ouvert, il a
              la place de descendre sans couvrir le bas de la fenêtre. */}
          {editable && (
            <MenuColonnes colonnes={colonnes} onBasculer={montrerColonne} genre={genre}
              garder={garderColonnes} onGarder={setGarderColonnes} reglagesPrets={!!reglagesDocs} />
          )}
          <div>
            <Label className="text-xs mb-1.5 block">Date de la pièce</Label>
            {/* Sans la permission d'antidater, la date se lit mais ne se
                change pas : le serveur refuserait, autant ne pas
                proposer le geste. */}
            <Input type="date" value={datePiece}
              max={new Date().toISOString().slice(0, 10)}
              disabled={!peut("pieces:antidater")}
              onChange={e => setDatePiece(e.target.value)} className="h-9" />
            <p className="mt-1 text-[11px] text-muted-foreground">
              La date de l'affaire, pas celle de la saisie. Le mouvement
              de caisse, lui, ne bouge pas : l'argent est entré dans le
              tiroir quand il y est entré.
            </p>
          </div>
          <div>
            <Label className="text-xs mb-1.5 block">Date d'échéance</Label>
            <Input type="date" value={dateEcheance}
              onChange={e => setDateEcheance(e.target.value)} className="h-9" />
          </div>
          <div>
            <Label className="text-xs mb-1.5 block">
              {piece.type_piece.endsWith("fournisseur") || piece.type_piece === "bon_reception"
                ? "Numéro de la facture du fournisseur"
                : "Référence du client"}
            </Label>
            <Input value={reference} onChange={e => setReference(e.target.value)}
              placeholder={piece.type_piece.endsWith("fournisseur") || piece.type_piece === "bon_reception"
                ? "Le numéro sur SON papier"
                : "Son bon de commande, sa référence"}
              className="h-9 font-mono" />
            <p className="mt-1 text-[11px] text-muted-foreground">
              Se pose même sur une pièce figée, et se retrouve dans la recherche.
            </p>
          </div>
          <div>
            <Label className="text-xs mb-1.5 block">Note</Label>
            <Input value={note} onChange={e => setNote(e.target.value)}
              placeholder="Conditions, remarques..." className="h-9" />
          </div>

          {/* D58 : ce que les colonnes cachées portent */}
          {editable && (
            <BandeauColonnes colonnes={colonnes} lignes={lignes} onMontrer={c => montrerColonne(c, true)} />
          )}

          {/* Lignes — brouillon uniquement */}
          {editable && (
            <div>
              <Label className="text-xs mb-1.5 block">
                Articles ({lignes.length})
              </Label>
              {chargeLignes ? (
                <div className="flex items-center gap-2 text-sm text-muted-foreground py-3">
                  <Loader2 className="h-4 w-4 animate-spin" /> Chargement…
                </div>
              ) : (
                <div className="border border-border rounded-md divide-y divide-border
                                max-h-64 overflow-auto">
                  {lignes.map((l, i) => (
                    <div key={`${l.article_id}-${i}`}
                      className="flex items-center gap-2 px-3 py-2">
                      <div className="flex-1 min-w-0">
                        <p className="text-sm truncate">{l.article_nom}</p>
                        <p className="text-xs text-muted-foreground">
                          {l.prix_unitaire == null ? "prix masqué" : fmt(l.prix_unitaire)} / {l.unite_libelle}
                        </p>
                      </div>
                      <Input type="number" min="0" step="any"
                        value={l.quantite}
                        disabled={!lignesModifiables}
                        onChange={e => changerQuantite(i, e.target.value)}
                        className="h-8 w-24 text-sm text-right" />
                      <span className="w-28 text-right text-sm font-medium">
                        {l.prix_unitaire == null ? "—" : fmt(Math.round(l.prix_unitaire * l.quantite))}
                      </span>
                      {lignesModifiables && (
                        <button onClick={() => retirerLigne(i)}
                          title="Retirer cette ligne"
                          className="p-1 text-muted-foreground hover:text-destructive">
                          <X className="h-4 w-4" />
                        </button>
                      )}
                    </div>
                  ))}
                  {lignes.length === 0 && (
                    <p className="text-sm text-muted-foreground px-3 py-3">
                      Aucune ligne.
                    </p>
                  )}
                </div>
              )}
              <div className="flex justify-between mt-2 text-sm">
                <span className="text-muted-foreground">
                  {prixMasques
                    ? "Les prix d'achat ne sont pas ouverts à votre compte : les lignes se lisent, la note et les dates se modifient."
                    : "Retirer une ligne non livrée puis valider — la pièce d'origine reste liée."}
                </span>
                <strong>{prixMasques ? "—" : fmt(totalEdit)}</strong>
              </div>
            </div>
          )}

          {!editable && (
            <p className="text-xs text-muted-foreground">
              Pièce {piece?.statut} : seules la note et l'échéance sont
              modifiables. Pour corriger les montants, émettre un avoir.
            </p>
          )}
          <div className="flex gap-2">
            <Button variant="outline" onClick={onFermer} className="flex-1">Annuler</Button>
            <Button onClick={handleSauvegarder}
              disabled={chargement} className="flex-1">
              {chargement ? <Loader2 className="h-4 w-4 animate-spin" /> : "Sauvegarder"}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

// =====================================================================
//  Page Pièces
// =====================================================================

export function Pieces({ onOuvrirFicheClient, onOuvrirFicheFournisseur, onHistorique }: {
  onOuvrirFicheClient?: (clientId: string) => void;
  onOuvrirFicheFournisseur?: (fournisseurId: string) => void;
  /** Absent sans `journal:lire` : pas de bouton. */
  onHistorique?: (pieceId: string, numero: string) => void;
}) {
  const [onglet, setOnglet] = useState<"client"|"fournisseur">("client");
  const [pieces, setPieces] = useState<Piece[]>([]);
  const [chargement, setChargement] = useState(true);

  // Filtre rapide (pills) + recherche
  const [filtreTypeRapide, setFiltreTypeRapide] = useState("tous");
  const [recherche, setRecherche] = useState("");

  // Filtres avancés
  const [filtresAvances, setFiltresAvances] = useState<FiltresState>(FILTRES_VIDES);

  // Tri
  const [triCol, setTriCol] = useState<"date"|"numero"|"tiers"|"montant">("date");
  const [triSens, setTriSens] = useState<"desc"|"asc">("desc");

  // Modals
  const [modalNouv, setModalNouv] = useState(false);
  // D72 : une facture naît d'une vente ou d'un achat, jamais à la main. Ni
  // création, ni copie, ni conversion, ni brouillon à valider.
  const simplifie = useSimplifie();
  useActionsPalette("pieces", simplifie ? [] : [
    { id: "pieces:nouvelle", libelle: "Nouvelle pièce", groupe: "Sur cette page",
      detail: "Devis, commande, bon de livraison, facture…",
      droit: "pieces:creer", executer: () => setModalNouv(true) },
  ], [simplifie]);
  const [factureAValider, setFactureAValider] = useState<Piece | null>(null);
  const [pieceAModifier, setPieceAModifier] = useState<Piece | null>(null);
  const [pieceAEncaisser, setPieceAEncaisser] = useState<Piece | null>(null);
  const [achatAAnnuler, setAchatAAnnuler] = useState<Piece | null>(null);
  const [impressionEnCours, setImpressionEnCours] = useState<string | null>(null);
  const [pieceApercue, setPieceApercue] = useState<Piece | null>(null);
  // Suivi de livraison : réglage, comme le bon de sortie. Désactivé, la
  // colonne et l'action disparaissent — la plupart des commerçants
  // remettent la marchandise au comptoir et n'ont rien à suivre.
  const [suiviLivraison, setSuiviLivraison] = useState(false);
  const [pieceALivrer, setPieceALivrer] = useState<Piece | null>(null);
  // Bon de sortie : réglage d'atelier. Inutile pour un commerce où le
  // vendeur remet lui-même la marchandise ; indispensable quand le
  // magasin est séparé de la caisse.
  const [bonSortieActif, setBonSortieActif] = useState(false);

  // Retours depuis Pièces : l'écran devient le point unique où l'on
  // agit sur une facture. La fenêtre est celle de l'écran Retours
  // (components/ModalsRetour) — pas une copie.
  const [venteRetour, setVenteRetour] = useState<Vente | null>(null);
  const [articlesRetour, setArticlesRetour] = useState<ArticleAchat[]>([]);
  // Conversion d'un avoir en espèces : le client renonce à son crédit.
  const [avoirARembourser, setAvoirARembourser] = useState<Piece | null>(null);
  const [montantRembours, setMontantRembours] = useState("");
  const [modeRembours, setModeRembours] = useState("especes");
  const [remboursEnCours, setRemboursEnCours] = useState(false);

  // Type effectif
  const filtreTypeEffectif = filtresAvances.type_piece !== "tous"
    ? filtresAvances.type_piece : filtreTypeRapide;
  const surRetours = filtreTypeEffectif === FILTRE_RETOURS;
  // Ce que le serveur filtre : « Retours » lui demande les factures.
  const typeServeur = surRetours ? "facture" : filtreTypeEffectif;
  // Le nombre sur la pastille « Retours », gardé depuis la dernière
  // liste qui contenait les factures (Tout, Factures, Retours).
  const [nbRetours, setNbRetours] = useState(0);
  // Le filtre « Commandes » cree une commande, « Factures » une facture :
  // le type n'est redemande que sur « Tout ». Un type qu'on ne cree pas
  // a la main (avoir fournisseur) retombe sur le choix.
  const TYPES_CREABLES: Record<string, string> = {
    devis: "Nouveau devis", commande_client: "Nouvelle commande",
    bon_livraison: "Nouveau bon de livraison", facture: "Nouvelle facture",
    avoir_client: "Nouvel avoir",
    bon_commande_fournisseur: "Nouveau bon de commande",
    bon_reception: "Nouveau bon de réception", facture_fournisseur: "Nouvelle facture fournisseur",
  };
  const typeImpose = TYPES_CREABLES[filtreTypeEffectif] ? filtreTypeEffectif : undefined;
  const libelleCreation = typeImpose
    ? TYPES_CREABLES[typeImpose]
    : onglet === "client" ? "Nouvelle pièce client" : "Nouvelle pièce fournisseur";

  const charger = useCallback(async () => {
    setChargement(true);
    try {
      let data: Piece[];
      if (onglet === "client") {
        data = await invoke<Piece[]>("lire_toutes_pieces_client", {
          typeFiltre:        typeServeur === "tous" ? null : typeServeur,
          statut:            filtresAvances.statut === "tous" ? null : filtresAvances.statut,
          recherche:         recherche || null,
          dateDebut:         filtresAvances.date_debut ? filtresAvances.date_debut + "T00:00:00" : null,
          dateFin:           filtresAvances.date_fin   ? filtresAvances.date_fin   + "T23:59:59" : null,
          montantMin:        lireMontant(filtresAvances.montant_min),
          montantMax:        lireMontant(filtresAvances.montant_max),
          // `impayeSeulement` : la cle etait mal ecrite (impaySeulement)
          // et le serveur ne la lisait pas — la case ne filtrait rien.
          impayeSeulement:   filtresAvances.impaye_seulement    || null,
          enRetardSeulement: filtresAvances.en_retard_seulement || null,
          clientId:          filtresAvances.client_id !== "tous" ? filtresAvances.client_id : null,
        });
      } else {
        data = await invoke<Piece[]>("lire_toutes_pieces_fournisseur", {
          typeFiltre: filtreTypeEffectif === "tous" ? null : filtreTypeEffectif,
          statut:     filtresAvances.statut === "tous" ? null : filtresAvances.statut,
          recherche:  recherche || null,
          fournisseurId: filtresAvances.client_id !== "tous" ? filtresAvances.client_id : null,
          dateDebut:  filtresAvances.date_debut ? filtresAvances.date_debut + "T00:00:00" : null,
          dateFin:    filtresAvances.date_fin   ? filtresAvances.date_fin   + "T23:59:59" : null,
        });
      }
      setPieces(data);
      if (onglet === "client" && ["tous", "facture", FILTRE_RETOURS].includes(filtreTypeEffectif)) {
        setNbRetours(data.filter(aEuUnRetour).length);
      }
    } catch (e) {
      console.error("Erreur pièces :", e);
      setPieces([]);
    } finally { setChargement(false); }
  }, [onglet, filtreTypeEffectif, typeServeur, filtresAvances, recherche]);

  useEffect(() => {
    setFiltreTypeRapide("tous");
    setFiltresAvances(FILTRES_VIDES);
    setRecherche("");
  }, [onglet]);

  useEffect(() => { charger(); }, [charger]);

  // Filtres locaux : l'echeance (existait, ne s'appliquait pas) et la
  // livraison — deux axes que la liste porte deja sur chaque piece.
  const aujourdHui = new Date();
  const dansJours = (d: string, n: number) => {
    const e = new Date(d);
    const diff = (e.getTime() - aujourdHui.getTime()) / 86_400_000;
    return diff >= 0 && diff <= n;
  };
  const piecesFiltrees = pieces.filter(p => {
    if (surRetours && !aEuUnRetour(p)) return false;
    if (filtresAvances.echeance !== "toutes") {
      if (!p.date_echeance) return false;
      const close = ["paye", "annule", "transfere", "validee"].includes(p.statut);
      const e = new Date(p.date_echeance);
      if (filtresAvances.echeance === "depassee" && (close || e >= aujourdHui)) return false;
      if (filtresAvances.echeance === "cette_semaine" && !dansJours(p.date_echeance, 7)) return false;
      if (filtresAvances.echeance === "ce_mois"
          && (e.getMonth() !== aujourdHui.getMonth() || e.getFullYear() !== aujourdHui.getFullYear())) return false;
    }
    if (suiviLivraison && filtresAvances.livraison !== "tous") {
      // Une piece qui ne livre rien (devis, avoir) n'a pas d'etat : elle
      // sort du filtre plutot que de passer pour « non livree ».
      if (!p.etat_livraison || p.etat_livraison === "sans_objet") return false;
      if (p.etat_livraison !== filtresAvances.livraison) return false;
    }
    return true;
  });

  // Tri local
  const piecesTri = [...piecesFiltrees].sort((a, b) => {
    let va: any, vb: any;
    switch (triCol) {
      case "date":    va = a.date_piece; vb = b.date_piece; break;
      case "numero":  va = a.numero;     vb = b.numero;     break;
      case "tiers":   va = a.tiers_nom;  vb = b.tiers_nom;  break;
      case "montant": va = a.total_net;  vb = b.total_net;  break;
      default:        va = a.date_piece; vb = b.date_piece;
    }
    if (va < vb) return triSens === "asc" ? -1 : 1;
    if (va > vb) return triSens === "asc" ? 1 : -1;
    return 0;
  });

  function toggleTri(col: typeof triCol) {
    if (triCol === col) setTriSens(s => s === "asc" ? "desc" : "asc");
    else { setTriCol(col); setTriSens("desc"); }
  }

  function Th({ col, label, align = "left" }: {
    col: typeof triCol; label: string; align?: string;
  }) {
    const actif = triCol === col;
    return (
      <th onClick={() => toggleTri(col)}
        className={`px-3 py-2.5 text-${align} text-xs font-medium
                    text-muted-foreground cursor-pointer select-none
                    hover:text-foreground whitespace-nowrap`}>
        {label}{actif && <span className="ml-1">{triSens === "asc" ? "↑" : "↓"}</span>}
      </th>
    );
  }

  async function handleDupliquer(p: Piece) {
    try {
      const res = await invoke<any>("dupliquer_piece", { pieceId: p.id });
      await message(`Copie créée — ${res.numero}`, { title: "Dupliqué", kind: "info" });
      charger();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    }
  }

  async function handleAnnuler(p: Piece) {
    if (!await confirm(`Annuler ${p.numero} ? Cette action est irréversible.`,
      { title: "Annuler la pièce", kind: "warning" })) return;
    try {
      await invoke("annuler_piece", { pieceId: p.id, motif: null });
      charger();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    }
  }

  /**
   * Annuler une facture fournisseur par un avoir.
   *
   * Le pendant de l'annulation par avoir côté client, sauf qu'il n'y a
   * pas de vente derrière : c'est un retour intégral. La marchandise
   * repart, et l'avoir vient en déduction de la dette — ou le
   * fournisseur rembourse, si on le lui demande. La fenêtre
   * `ModalAnnulerAchat` pose la question ; ne rien faire y est un choix.
   */
  async function handleAvoirFournisseur(p: Piece, moyen: string | null) {
    setAchatAAnnuler(null);
    try {
      const res = await invoke<any>("annuler_facture_fournisseur_par_avoir", {
        pieceId: p.id,
        modeResolution: moyen ? "remboursement" : "avoir",
        modeEncaissement: moyen,
        utilisateurRole: UTILISATEUR_ACTIF?.role ?? "employe",
      });
      await message(
        `${res.numero} créé.`
        + (res.rembourse > 0 ? `\nLe fournisseur rend ${formaterMontant(res.rembourse)}.` : "")
        + (res.facture_annulee ? "" : `\n${p.numero} reste dans la liste, soldée par cet avoir : la dette tient compte de ce qui a déjà été payé ou rendu.`),
        { title: "Avoir fournisseur", kind: "info" });
      charger();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    }
  }

  // `genererImpression` est le point d'entree unique : il dispatche
  // A4, A5, thermique et bon de sortie. L'ancien couple
  // genererPieceHTML / genererTicketThermique laissait chaque appelant
  // choisir, et le bon de sortie leur aurait echappe.
  // Lu une fois : le réglage ne change pas pendant qu'on imprime.
  useEffect(() => {
    invoke<boolean>("lire_config_bon_sortie")
      .then(setBonSortieActif)
      .catch(() => setBonSortieActif(false));
    invoke<boolean>("lire_config_suivi_livraison")
      .then(setSuiviLivraison)
      .catch(() => setSuiviLivraison(false));
  }, []);

  async function handleImprimer(p: Piece, format: FormatImpression = "a4") {
    setImpressionEnCours(p.id);
    try {
      const donnees = await invoke<any>("lire_donnees_piece", { pieceId: p.id });
      // v3 (A-2) : l'habillage du genre de la pièce (Paramètres → Documents).
      const habillage = await chargerHabillage(genreDePiece(donnees.piece?.type_piece));
      const suffixe = format === "bon_sortie" ? "-BS" : "";
      // Le duplicata : le serveur note l'impression et dit si c'en est
      // un. Sans sa réponse, on n'imprime pas (lib/duplicata.ts).
      let verdict;
      try {
        verdict = await noterImpression("piece_commerciale", p.id, format);
      } catch (e) {
        await message(refusImpression(e), { title: "Impression", kind: "error" });
        return;
      }
      await invoke("imprimer_piece", {
        html: genererImpression(donnees, format, { ...habillage, duplicata: marque(verdict) }),
        nomFichier: `${p.numero.replace(/\//g, "-")}${suffixe}.html`,
      });
    } catch (e) {
      await message(`Erreur impression : ${e}`, { title: "Erreur", kind: "error" });
    } finally { setImpressionEnCours(null); }
  }

  /**
   * Ouvre la fenêtre de retour d'une facture : la vente et toutes ses
   * lignes, à cocher (ce qui est déjà revenu est dit, et grisé s'il ne
   * reste rien). Le mode se choisit dans la fenêtre.
   */
  async function ouvrirRetour(p: Piece) {
    try {
      const venteId = await invoke<string | null>("lire_vente_de_piece", {
        pieceId: p.id,
      });
      if (!venteId) {
        await message(
          "Cette facture est en brouillon : aucune vente n'existe encore, " +
          "il n'y a donc rien à retourner. La valider d'abord.",
          { title: "Retour impossible", kind: "warning" },
        );
        return;
      }
      // Lot D.12 : la vente se cherche par le numéro de SA facture, par la
      // lecture paginée — plus seulement parmi les 50 dernières ventes.
      const [ventes, arts] = await Promise.all([
        invoke<{ donnees: Vente[] }>("lire_ventes_recentes_paginee", {
          page: 0, limite: 50, recherche: p.numero,
          periode: null, dateDebut: null, dateFin: null,
        }),
        invoke<ArticleAchat[]>("lire_articles_avec_unites"),
      ]);
      const v = ventes.donnees.find(x => x.id === venteId);
      if (!v) {
        await message(
          `La vente de la facture ${p.numero} est introuvable.`,
          { title: "Retour impossible", kind: "warning" },
        );
        return;
      }
      setArticlesRetour(arts);
      setVenteRetour(v);
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    }
  }

  async function handleRembourserAvoir() {
    if (!avoirARembourser) return;
    setRemboursEnCours(true);
    try {
      const r = await invoke<{ montant_rembourse: number; solde: boolean }>(
        "rembourser_avoir", {
          pieceId: avoirARembourser.id,
          montant: parseMontant(montantRembours),
          mode: modeRembours,
          utilisateurRole: UTILISATEUR_ACTIF?.role ?? "employe",
        });
      setAvoirARembourser(null);
      await charger();
      await message(
        `${fmt(r.montant_rembourse)} remis au client.` +
        (r.solde ? "" : " Le solde reste disponible en avoir."),
        { title: "Avoir remboursé", kind: "info" },
      );
    } catch (e) {
      await message(`${e}`, { title: "Remboursement impossible", kind: "error" });
    } finally {
      setRemboursEnCours(false);
    }
  }

  function fermerRetour() {
    setVenteRetour(null);
  }

  /**
   * Facture ET bon de sortie : UN document de deux pages.
   *
   * Pas deux impressions enchaînées — `imprimer_facture` ferme toute
   * fenêtre `impression_*` avant d'ouvrir la sienne, donc la seconde
   * tuait la boîte de dialogue de la première avant que le caissier
   * ait cliqué. Une impression, deux pages.
   */
  async function handleImprimerLesDeux(p: Piece) {
    await handleImprimer(p, "a4_et_bon");
  }

  /**
   * Émettre un bon en brouillon : c'est LÀ que la marchandise bouge
   * (sort pour un BL, entre pour un BR). Avant, on prépare ; après, le
   * bon est figé — corriger le papier sans toucher le magasin était le
   * trou qu'on ferme. Pour corriger un bon émis : l'annuler (le stock
   * revient) et en refaire un.
   */
  async function handleEmettreBon(p: Piece) {
    const sort = p.type_piece === "bon_livraison";
    const ok = await confirm(
      `Émettre ${p.numero} ?\n\n` +
      (sort
        ? "La marchandise SORT du magasin maintenant, pour les quantités du bon."
        : "La marchandise ENTRE au magasin maintenant, pour les quantités du bon.") +
      "\n\nLe bon ne sera plus modifiable ensuite.",
      { title: "Émettre le bon", kind: "warning" },
    );
    if (!ok) return;
    try {
      await invoke("changer_statut_piece", { pieceId: p.id, nouveauStatut: "emis" });
      charger();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Émission", kind: "error" });
    }
  }

  async function handleConvertir(p: Piece) {
    const conv = onglet === "client"
      ? conversionClient(p.type_piece, suiviLivraison)
      : CONVERSIONS_FOURNISSEUR[p.type_piece];
    if (!conv) return;
    try {
      const res = await invoke<any>("convertir_piece", {
        pieceId: p.id, nouveauType: conv.type,
      });
      await message(`${res.numero} créé`, { title: "Transfert réussi", kind: "info" });
      charger();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    }
  }

  /**
   * Commande → bon de livraison ET facture, en une fois.
   *
   * Par `convertir_piece` il fallait choisir : la commande passe en
   * 'transfere' au premier transfert, l'autre document devenait donc
   * inatteignable. Ici les deux naissent dans la même transaction, et
   * la chaîne commande → BL → facture est conservée.
   */
  async function handleLivrerEtFacturer(p: Piece) {
    try {
      const res = await invoke<{
        bon_livraison: { numero: string }; facture: { numero: string };
      }>("convertir_commande_en_livraison_et_facture", { pieceId: p.id });
      await message(
        `${res.bon_livraison.numero} et ${res.facture.numero} créés.\n\n` +
        "La facture est en brouillon : la valider pour sortir le stock " +
        "et encaisser.",
        { title: "Livraison et facture", kind: "info" },
      );
      charger();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    }
  }

  // Un devis ou une commande n'a rien a payer : afficher un "reste"
  // egal au total ferait croire a un impaye. Seules les factures et les
  // avoirs portent un solde.
  const estFacture = (p: Piece) =>
    p.type_piece.startsWith("facture") || p.type_piece.startsWith("avoir");

  // Une piece annulee reste VISIBLE dans la liste — c'est la trace, et
  // la faire disparaitre serait pire — mais elle ne compte pour rien :
  // son montant n'est ni du, ni encaisse, ni un chiffre d'affaires.
  // L'additionner gonflait les totaux du bas d'ecran avec des documents
  // qu'on venait justement d'annuler. Meme sort pour une facture dont
  // la vente est IRRECOUVRABLE : elle se lit, en rouge, mais ne pese
  // dans aucun total — on n'attend plus cet argent.
  const horsTotal = (p: Piece) => p.statut === "annule" || !!p.irrecouvrable;
  const comptable = piecesTri.filter(p => !horsTotal(p));

  const totalNet  = comptable.reduce((s, p) => s + p.total_net, 0);
  const totalTTC  = comptable.reduce((s, p) => s + p.total_ttc, 0);
  // La marchandise revenue (au prix de la vente) : le pied la déduit.
  const totalRevenu = comptable.reduce((s, p) => s + (p.retour?.montant ?? 0), 0);
  // Le pied de tableau additionne les IMPAYÉS : le crédit d'un avoir n'en
  // est pas un, il ne s'y ajoute pas.
  const estImpayable = (p: Piece) => p.type_piece.startsWith("facture");
  const totalPaye = comptable
    .filter(estImpayable).reduce((s, p) => s + encaisse(p), 0);
  const totalReste = comptable
    .filter(estImpayable).reduce((s, p) => s + (p.reste ?? 0), 0);
  const nbAnnulees = piecesTri.filter(p => p.statut === "annule").length;
  const nbIrrecouvrables = piecesTri.filter(p => p.irrecouvrable && p.statut !== "annule").length;
  const nbHorsTotal = nbAnnulees + nbIrrecouvrables;
  const detailHorsTotal = [
    nbAnnulees > 0 ? `${nbAnnulees} annulée${nbAnnulees > 1 ? "s" : ""}` : "",
    nbIrrecouvrables > 0 ? `${nbIrrecouvrables} irrécouvrable${nbIrrecouvrables > 1 ? "s" : ""}` : "",
  ].filter(Boolean).join(", ");
  const pillsActuels = (onglet === "client" ? TYPES_PILLS_CLIENT : TYPES_PILLS_FOURNISSEUR)
    .filter(t => !(simplifie && PIECES_RETIREES.includes(t.value)));
  const labelTiers = onglet === "client" ? "Client" : "Fournisseur";

  return (
    <div className="flex-1 flex flex-col overflow-hidden">

      {/* ── En-tête ── */}
      <div className="px-6 pt-5 pb-0 bg-card border-b border-border shrink-0">
        <h1 className="text-xl font-semibold mb-4">Pièces commerciales</h1>

        {/* Onglets Client / Fournisseur */}
        <div className="flex gap-1">
          {[
            { key: "client",      label: "Pièces client",      icone: Receipt    },
            // Les montants d'une pièce fournisseur sont des prix
            // d'achat : sans `achats:creer` ni `achats:lire_prix`, le
            // serveur les rend à null (v3, C-1). L'onglet ne s'offre pas.
            ...(peutUne("achats:creer", "achats:lire_prix")
              ? [{ key: "fournisseur", label: "Pièces fournisseur", icone: ShoppingBag }]
              : []),
          ].map(o => {
            const Icone = o.icone;
            return (
              <button key={o.key} onClick={() => setOnglet(o.key as any)}
                className={`flex items-center gap-2 px-5 py-2.5 text-sm
                            font-medium border-b-2 transition-colors -mb-px ${
                  onglet === o.key
                    ? "border-primary text-primary"
                    : "border-transparent text-muted-foreground hover:text-foreground"
                }`}>
                <Icone className="h-4 w-4" />{o.label}
              </button>
            );
          })}
        </div>
      </div>

      {/* ── Barre pills + recherche + CRÉER ── */}
      <div className="px-6 py-2.5 border-b border-border bg-muted/20
                      flex items-center gap-2 flex-wrap shrink-0">

        {/* Pills type */}
        <div className="flex items-center gap-1 flex-wrap">
          {pillsActuels.map(t => {
            const Icone = t.icone;
            const actif = filtreTypeRapide === t.value
              && filtresAvances.type_piece === "tous";
            return (
              <button key={t.value}
                onClick={() => {
                  setFiltreTypeRapide(t.value);
                  setFiltresAvances(prev => ({ ...prev, type_piece: "tous" }));
                }}
                className={`flex items-center gap-1.5 px-2.5 py-1.5
                            rounded-full text-xs font-medium border
                            transition-colors ${
                  actif
                    ? "bg-primary text-primary-foreground border-primary"
                    : "bg-background border-border text-muted-foreground hover:border-foreground"
                }`}>
                <Icone className="h-3 w-3" />{t.label}
                {t.value === FILTRE_RETOURS && nbRetours > 0 && (
                  <span className={`ml-0.5 rounded-full px-1.5 text-[10px] ${
                    actif ? "bg-primary-foreground/20" : "bg-orange-100 text-orange-900"}`}>
                    {nbRetours}
                  </span>
                )}
              </button>
            );
          })}
        </div>

        <div className="w-px h-5 bg-border" />

        {/* Recherche */}
        <div className="relative">
          <Search className="absolute left-2.5 top-2 h-3.5 w-3.5 text-muted-foreground" />
          <Input value={recherche}
            onChange={e => setRecherche(e.target.value)}
            placeholder={`Numéro, ${labelTiers.toLowerCase()}...`}
            className="h-8 text-xs w-44 pl-8 bg-background" />
          {recherche && (
            <button onClick={() => setRecherche("")}
              className="absolute right-2 top-2 text-muted-foreground">
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>

        {/* Du → au : la même paire que les filtres avancés, à portée
            de main. Vide = tout. */}
        <div className="flex items-center gap-1">
          <Input type="date" value={filtresAvances.date_debut}
            onChange={e => setFiltresAvances(prev => ({ ...prev, date_debut: e.target.value }))}
            className="h-8 text-xs w-[8.5rem] bg-background" title="Du" />
          <span className="text-xs text-muted-foreground">→</span>
          <Input type="date" value={filtresAvances.date_fin}
            onChange={e => setFiltresAvances(prev => ({ ...prev, date_fin: e.target.value }))}
            className="h-8 text-xs w-[8.5rem] bg-background" title="Au" />
          {(filtresAvances.date_debut || filtresAvances.date_fin) && (
            <button className="text-muted-foreground" title="Toutes les dates"
              onClick={() => setFiltresAvances(prev => ({ ...prev, date_debut: "", date_fin: "" }))}>
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>

        {/* ← BOUTON CRÉER contextuel : le filtre dit déjà le type */}
        {!simplifie && (
          <Button size="sm" onClick={() => setModalNouv(true)}
            className="gap-1.5">
            <Plus className="h-3.5 w-3.5" />
            {libelleCreation}
          </Button>
        )}

        {/* Compteur */}
        <div className="ml-auto flex items-center gap-3 text-xs text-muted-foreground">
          <span>{piecesTri.length} pièce{piecesTri.length > 1 ? "s" : ""}</span>
          {nbHorsTotal > 0 && (
            <span title="Les pièces annulées et les factures irrécouvrables ne sont comptées dans aucun total">
              dont {detailHorsTotal}, hors total
            </span>
          )}
          {comptable.length > 0 && (
            <span className="font-semibold text-foreground">{fmt(totalNet)}</span>
          )}
        </div>
      </div>

      {/* ── Filtres avancés inline ── */}
      <div className="shrink-0">
        <FiltresAvances
          filtres={filtresAvances}
          onChange={f => {
            setFiltresAvances(f);
            if (f.type_piece !== "tous") setFiltreTypeRapide("tous");
          }}
          cote={onglet}
          suiviLivraison={suiviLivraison}
        />
        {(montantIllisible(filtresAvances.montant_min) || montantIllisible(filtresAvances.montant_max)) && (
          <p role="alert" className="mt-2 text-xs text-red-600">
            Montant illisible : la liste n'est pas filtrée sur ce montant.
          </p>
        )}
      </div>

      {/* ── Tableau ── */}
      <div className="flex-1 overflow-auto">
        {chargement ? (
          <div className="flex justify-center py-16">
            <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
          </div>
        ) : piecesTri.length === 0 ? (
          <div className="flex flex-col items-center justify-center h-full
                          text-muted-foreground gap-3">
            <FileText className="h-10 w-10 opacity-20" />
            <p className="text-sm">Aucune pièce trouvée</p>
            {!simplifie && (
              <Button size="sm" variant="outline" onClick={() => setModalNouv(true)}>
                <Plus className="h-3.5 w-3.5 mr-1" />
                Créer une pièce {onglet === "client" ? "client" : "fournisseur"}
              </Button>
            )}
          </div>
        ) : (
          <table className="w-full text-sm border-collapse">
            <thead className="sticky top-0 bg-muted/90 backdrop-blur-sm z-10">
              <tr className="border-b border-border">
                <Th col="date"    label="Date" />
                <Th col="numero"  label="Numéro" />
                <th className="px-3 py-2.5 text-left text-xs font-medium text-muted-foreground">
                  Type
                </th>
                <Th col="tiers"   label={labelTiers} />
                <th className="px-3 py-2.5 text-left text-xs font-medium text-muted-foreground">
                  Statut
                </th>
                <th className="px-3 py-2.5 text-left text-xs font-medium text-muted-foreground">
                  Échéance
                </th>
                <Th col="montant" label="Total TTC" align="right" />
                <th className="px-3 py-2.5 text-right text-xs font-medium text-muted-foreground">
                  Payé
                </th>
                <th className="px-3 py-2.5 text-right text-xs font-medium text-muted-foreground">
                  Reste
                </th>
                <th className="px-3 py-2.5 text-xs font-medium text-muted-foreground w-40">
                  Actions
                </th>
              </tr>
            </thead>
            <tbody>
              {piecesTri.map((p, i) => {
                const conv = onglet === "client"
                  ? conversionClient(p.type_piece, suiviLivraison)
                  : CONVERSIONS_FOURNISSEUR[p.type_piece];
                const peutTransferer = !simplifie && conv &&
                  !["transfere","annule","validee","paye"].includes(p.statut);
                // Cote fournisseur aussi : une FAF naît en brouillon
                // depuis un bon de réception, et c'est la validation qui
                // crée la dette et sort l'argent du tiroir.
                const peutValider = !simplifie &&
                  ["facture", "facture_fournisseur"].includes(p.type_piece) &&
                  p.statut === "brouillon";
                // Un bon en brouillon s'emet : c'est l'emission qui fait
                // bouger le stock. Une fois emis, il ne se modifie plus.
                const estUnBon = ["bon_livraison", "bon_reception"].includes(p.type_piece);
                const peutEmettre = !simplifie && estUnBon && p.statut === "brouillon";
                // D72 : une facture de vente ne se corrige pas, elle se rend.
                const peutModifier = !(simplifie && p.type_piece === "facture") &&
                  !["validee","annule","transfere","paye"].includes(p.statut) &&
                  !(estUnBon && p.statut === "emis");
                const enRetard = p.date_echeance &&
                  new Date(p.date_echeance) < new Date() &&
                  !["paye","annule","validee"].includes(p.statut) &&
                  !p.irrecouvrable;

                return (
                  <tr key={p.id}
                    className={`border-b border-border/50 hover:bg-accent/40
                                transition-colors group ${
                      p.irrecouvrable
                        // Toute la ligne en rouge : on n'attend plus cet
                        // argent, ça se voit sans lire le statut.
                        ? "bg-red-50 text-red-800 [&_.text-muted-foreground]:text-red-600/80"
                        // Toute la marchandise est revenue : la vente
                        // n'existe plus, la ligne s'efface sans disparaître.
                        : toutRevenu(p) ? "bg-muted/40 text-muted-foreground"
                        : i % 2 === 1 ? "bg-muted/20" : "bg-background"
                    }`}>

                    <td className="px-3 py-2 text-xs text-muted-foreground whitespace-nowrap">
                      {fmtDate(p.date_piece)}
                      {/* L'heure distingue deux pieces du meme jour pour
                          le meme tiers, et permet de retrouver
                          l'operation dans le journal. */}
                      <span className="block text-xs text-muted-foreground">
                        {fmtHeure(p.date_piece)}
                      </span>
                    </td>
                    <td className="px-3 py-2 font-mono text-xs font-medium">
                      {p.numero}
                      {p.piece_origine_id && (
                        <span className="ml-1 text-[10px] text-muted-foreground">↗</span>
                      )}
                      {p.reference && (
                        <span className="block text-[10px] font-normal text-muted-foreground"
                          title="Référence du tiers">
                          réf. {p.reference}
                        </span>
                      )}
                    </td>
                    <td className="px-3 py-2 text-xs text-muted-foreground">
                      {LABELS_TYPE[p.type_piece] ?? p.type_piece}
                    </td>
                    <td className="px-3 py-2">
                      <button
                        onClick={() => {
                          if (onglet === "client") onOuvrirFicheClient?.(p.tiers_id);
                          else onOuvrirFicheFournisseur?.(p.tiers_id);
                        }}
                        className="text-sm font-medium hover:text-primary
                                   hover:underline text-left transition-colors
                                   truncate max-w-[150px] block">
                        {p.tiers_nom}
                      </button>
                      <p className="text-xs text-muted-foreground">{p.tiers_code}</p>
                    </td>
                    <td className="px-3 py-2">
                      <span className={`inline-flex items-center px-2 py-0.5
                                        rounded-full text-xs font-medium
                                        ${p.irrecouvrable
                                          ? "bg-red-600 text-white"
                                          : toutRevenu(p) ? BADGE_RETOUR[p.retour!.etat].classe
                                          : COULEURS_STATUT[p.statut] ?? "bg-gray-100 text-gray-600"}`}
                        title={toutRevenu(p) ? detailRetour(p.retour!) : undefined}>
                        {p.irrecouvrable ? "Irrécouvrable"
                          : toutRevenu(p) ? BADGE_RETOUR[p.retour!.etat].label
                          : LABELS_STATUT[p.statut] ?? p.statut}
                      </span>
                      {/* Second axe, sous le statut de paiement : c'est
                          leur croisement qui dit « payé non livré ». */}
                      {suiviLivraison && badgeLivraison(p, onglet) && (
                        <span className={`inline-flex items-center px-2 py-0.5 mt-1
                                          rounded-full text-xs font-medium
                                          ${badgeLivraison(p, onglet)!.classe}`}>
                          {badgeLivraison(p, onglet)!.label}
                        </span>
                      )}
                      {p.retour?.etat === "partiel" && (
                        <span title={detailRetour(p.retour)}
                          className={`inline-flex items-center px-2 py-0.5 mt-1
                                      rounded-full text-xs font-medium
                                      ${BADGE_RETOUR.partiel.classe}`}>
                          {BADGE_RETOUR.partiel.label}
                        </span>
                      )}
                    </td>
                    <td className={`px-3 py-2 text-xs whitespace-nowrap ${
                      enRetard ? "text-red-500 font-medium" : "text-muted-foreground"
                    }`}>
                      {p.date_echeance ? fmtDate(p.date_echeance) : "—"}
                    </td>
                    <td className="px-3 py-2 text-right whitespace-nowrap">
                      <span className="font-semibold text-sm">{fmt(p.total_ttc)}</span>
                      {p.remise_montant > 0 && (
                        <p className="text-xs text-orange-800 font-normal">
                          −{fmt(p.remise_montant)}
                        </p>
                      )}
                      {deduitParAvoir(p) > 0 && (
                        <p className="text-xs text-muted-foreground font-normal">
                          −{fmt(deduitParAvoir(p))} déduits par avoir
                        </p>
                      )}
                      {p.retour && p.retour.montant > 0 && formesDuRetour(p.retour).map(f => (
                        <p key={f} className="text-xs text-muted-foreground font-normal"
                          title={detailRetour(p.retour!)}>
                          −{f}
                        </p>
                      ))}
                    </td>
                    <td className="px-3 py-2 text-right whitespace-nowrap
                                   text-sm text-green-700">
                      {estFacture(p) && encaisse(p) > 0
                        ? fmt(encaisse(p)) : "—"}
                    </td>
                    <td className="px-3 py-2 text-right whitespace-nowrap text-sm">
                      {/* Le reste d'un avoir est un CRÉDIT (à consommer, à
                          déduire), pas un impayé : il ne se lit pas en rouge. */}
                      {estFacture(p) && p.reste > 0
                        ? <span className={p.type_piece.startsWith("avoir")
                              ? "font-semibold text-amber-700" : "font-semibold text-red-600"}
                            title={p.type_piece.startsWith("avoir") ? "Crédit non consommé" : "Reste dû"}>
                            {fmt(p.reste)}
                          </span>
                        : <span className="text-muted-foreground">—</span>}
                    </td>
                    <td className="px-3 py-2">
                      <div className="flex items-center gap-1">
                        {/* Aperçu — voir avant de sortir la feuille. Le
                            document affiché est celui qui s'imprime. */}
                        <button onClick={() => setPieceApercue(p)}
                          title="Aperçu"
                          className="p-1.5 rounded hover:bg-muted transition-colors
                                     text-muted-foreground hover:text-foreground">
                          <Eye className="h-3.5 w-3.5" />
                        </button>
                        {/* Imprimer A4 — 1 copie */}
                        <button onClick={() => handleImprimer(p, "a4")}
                          disabled={impressionEnCours === p.id}
                          title="Imprimer A4"
                          className="p-1.5 rounded hover:bg-muted transition-colors
                                     text-muted-foreground hover:text-foreground">
                          {impressionEnCours === p.id
                            ? <Loader2 className="h-3.5 w-3.5 animate-spin" />
                            : <Printer className="h-3.5 w-3.5" />}
                        </button>
                        {/* A5 */}
                        <button onClick={() => handleImprimer(p, "a5")}
                          disabled={impressionEnCours === p.id}
                          title="Imprimer A5"
                          className="p-1.5 rounded hover:bg-muted transition-colors
                                     text-muted-foreground hover:text-foreground
                                     text-[10px] font-bold px-1">
                          A5
                        </button>
                        {/* Tout le reste dans un menu : la ligne portait
                            déjà six boutons, et les retours en ajoutent
                            trois. Seul A4 reste en accès direct, c'est
                            le geste courant. */}
                        <DropdownMenu>
                          {/* Pas de `asChild` : ce build de base-ui rend
                              son propre <button>, d'où un bouton dans un
                              bouton. On style le trigger directement. */}
                          <DropdownMenuTrigger
                            title="Autres actions"
                            className="p-1.5 rounded hover:bg-muted transition-colors
                                       text-muted-foreground hover:text-foreground">
                            <MoreHorizontal className="h-3.5 w-3.5" />
                          </DropdownMenuTrigger>
                          <DropdownMenuContent align="end" className="w-56">
                            {/* Les deux documents d'un coup : la
                                marchandise part avec sa facture. Par la
                                conversion simple il faudrait choisir. */}
                            {onglet === "client"
                              && p.type_piece === "commande_client"
                              && peutTransferer && (
                              <>
                                <DropdownMenuItem
                                  onClick={() => handleLivrerEtFacturer(p)}>
                                  <Truck className="h-3.5 w-3.5 mr-2" />
                                  → Livraison + facture
                                </DropdownMenuItem>
                                <DropdownMenuSeparator />
                              </>
                            )}
                            {/* Seuls les BONS constatent un mouvement
                                physique, et eux seuls déplacent le
                                stock. Proposer « Livraison » sur une
                                commande ou une facture enregistrerait un
                                « livré » sans qu'un sac ne bouge — un
                                bouton qui ment est pire que pas de
                                bouton. */}
                            {/* Pas en brouillon : le bon se prépare, rien ne
                                bouge ; c'est « Émettre » qui livre tout, et
                                on corrige ensuite ligne à ligne. */}
                            {suiviLivraison && !simplifie &&
                              ["bon_livraison", "bon_reception"]
                                .includes(p.type_piece) &&
                              p.statut !== "brouillon" && (
                              <>
                                <DropdownMenuItem onClick={() => setPieceALivrer(p)}>
                                  <Truck className="h-3.5 w-3.5 mr-2" />
                                  {onglet === "client" ? "Livraison" : "Réception"}
                                </DropdownMenuItem>
                                <DropdownMenuSeparator />
                              </>
                            )}
                            <DropdownMenuItem onClick={() => handleImprimer(p, "a5")}>
                              <Printer className="h-3.5 w-3.5 mr-2" /> Imprimer A5
                            </DropdownMenuItem>
                            <DropdownMenuItem
                              onClick={() => handleImprimer(p, "thermique_80")}>
                              <Printer className="h-3.5 w-3.5 mr-2" /> Ticket 80 mm
                            </DropdownMenuItem>

                            {bonSortieActif && p.type_piece === "facture" && (
                              <>
                                <DropdownMenuSeparator />
                                <DropdownMenuItem
                                  onClick={() => handleImprimer(p, "bon_sortie")}>
                                  <PackageCheck className="h-3.5 w-3.5 mr-2" />
                                  Bon de sortie
                                </DropdownMenuItem>
                                <DropdownMenuItem
                                  onClick={() => handleImprimerLesDeux(p)}>
                                  <PackageCheck className="h-3.5 w-3.5 mr-2" />
                                  Facture + bon de sortie
                                </DropdownMenuItem>
                              </>
                            )}

                            {/* Le « reste » d'un AVC est son crédit non
                                consommé (D44) : à zéro, il n'y a plus
                                rien à rembourser. */}
                            {p.type_piece === "avoir_client" && p.reste > 0 && (
                              <>
                                <DropdownMenuSeparator />
                                <DropdownMenuItem onClick={() => {
                                  setAvoirARembourser(p);
                                  setMontantRembours(String(p.reste));
                                  setModeRembours("especes");
                                }}>
                                  <Wallet className="h-3.5 w-3.5 mr-2" />
                                  Rembourser en espèces
                                </DropdownMenuItem>
                              </>
                            )}

                            {/* Retours : facture seulement. Un devis n'a
                                rien livré, un avoir corrige déjà. */}
                            {p.type_piece === "facture" && (
                              <>
                                <DropdownMenuSeparator />
                                {/* Une entrée : la fenêtre coche les
                                    articles et choisit rembourser, avoir
                                    (pas pour un passant, D40) ou échange. */}
                                <DropdownMenuItem onClick={() => ouvrirRetour(p)}>
                                  <RotateCcw className="h-3.5 w-3.5 mr-2" />
                                  {simplifie ? "Rembourser ou échanger…" : "Retour ou échange…"}
                                </DropdownMenuItem>
                              </>
                            )}
                          </DropdownMenuContent>
                        </DropdownMenu>
                        {peutTransferer && (
                          <button onClick={() => handleConvertir(p)}
                            title={conv!.label}
                            className="flex items-center gap-0.5 px-2 py-1 rounded
                                       text-xs hover:bg-muted transition-colors
                                       text-muted-foreground hover:text-primary
                                       whitespace-nowrap">
                            <ArrowRight className="h-3 w-3" />
                            {/* `invisible` et non `hidden` : `display:none`
                                donne une largeur nulle, donc le libellé
                                qui réapparaît au survol élargit la
                                colonne — et comme le tableau est en
                                largeur automatique, TOUTES les colonnes
                                se recalculent : la table entière sautait
                                au passage de la souris. `visibility`
                                garde la place réservée. */}
                            <span className="invisible group-hover:visible">
                              {conv!.label}
                            </span>
                          </button>
                        )}
                        {peutValider && (
                          <button onClick={() => setFactureAValider(p)}
                            title="Valider → Vente"
                            className="flex items-center gap-1 px-2 py-1 rounded
                                       text-xs font-medium border transition-colors
                                       text-green-700 border-green-200
                                       hover:bg-green-50 hover:border-green-400
                                       whitespace-nowrap">
                            <CheckCircle2 className="h-3.5 w-3.5" /> Valider
                          </button>
                        )}

                        {peutEmettre && (
                          <button onClick={() => handleEmettreBon(p)}
                            title={p.type_piece === "bon_livraison"
                              ? "Émettre : la marchandise sort du magasin"
                              : "Émettre : la marchandise entre au magasin"}
                            className="flex items-center gap-1 px-2 py-1 rounded
                                       text-xs font-medium border transition-colors
                                       text-green-700 border-green-200
                                       hover:bg-green-50 hover:border-green-400
                                       whitespace-nowrap">
                            <CheckCircle2 className="h-3.5 w-3.5" /> Émettre
                          </button>
                        )}

                        {/* Encaisser — facture avec reste dû */}
                        {p.type_piece.startsWith("facture")
                          && (p.reste ?? 0) > 0
                          && !["annule","transfere","brouillon"].includes(p.statut)
                          && (p.type_piece === "facture"
                            ? commandeEncaissement(peut) !== null
                            : peut("fournisseurs:regler")) && (
                          <button onClick={() => setPieceAEncaisser(p)}
                            title="Encaisser un règlement"
                            className="px-2 py-1 rounded-md text-xs font-medium
                                       border text-emerald-700 border-emerald-200
                                       hover:bg-emerald-50 hover:border-emerald-400
                                       whitespace-nowrap">
                            ₣ Encaisser
                          </button>
                        )}

                        {/* Modifier — si pas validée/annulée, ni bon émis */}
                        {peutModifier && (
                          <button onClick={() => setPieceAModifier(p)}
                            title="Modifier"
                            className="p-1.5 rounded hover:bg-muted transition-colors
                                       text-muted-foreground hover:text-blue-600">
                            <Edit2 className="h-3.5 w-3.5" />
                          </button>
                        )}

                        {/* Dupliquer */}
                        {!simplifie && (
                          <button onClick={() => handleDupliquer(p)}
                            title="Dupliquer"
                            className="p-1.5 rounded hover:bg-muted transition-colors
                                       text-muted-foreground hover:text-foreground">
                            <Copy className="h-3.5 w-3.5" />
                          </button>
                        )}

                        {/* Historique — tout ce qui a touché cette pièce */}
                        {onHistorique && (
                          <button onClick={() => onHistorique(p.id, p.numero)}
                            title="Historique" aria-label={`Historique ${p.numero}`}
                            className="p-1.5 rounded hover:bg-muted transition-colors
                                       text-muted-foreground hover:text-foreground">
                            <History className="h-3.5 w-3.5" />
                          </button>
                        )}

                        {/* Annuler — `peut_annuler` refuse aussi `paye`
                            et `transfere`. Les proposer donnait un
                            bouton qui échoue à tous les coups, ce qui
                            est pire que pas de bouton. */}
                        {/* Avoir fournisseur — une FAF déjà validée ne
                            s'annule plus par `annuler_piece` : elle a
                            produit une dette et du stock. Il lui faut un
                            avoir, comme à une facture client. */}
                        {p.type_piece === "facture_fournisseur" &&
                          ["emis","paye"].includes(p.statut) && peut("achats:creer") && (
                          <button onClick={() => setAchatAAnnuler(p)}
                            title="Annuler l'achat…" aria-label={`Annuler l'achat ${p.numero}`}
                            className="p-1.5 rounded hover:bg-muted transition-colors
                                       text-muted-foreground hover:text-amber-800">
                            <Gift className="h-3.5 w-3.5" />
                          </button>
                        )}

                        {/* Une facture fournisseur sans bon a fait entrer la
                            marchandise elle-même : `annuler_piece` la
                            refuse, l'avoir ci-dessus est son seul chemin.
                            Un avoir fournisseur, lui, l'a fait repartir. */}
                        {/* D72 : une facture naît d'une vente ; elle ne
                            s'annule pas, elle se rend (« Tout rendre »). */}
                        {!(simplifie && p.type_piece === "facture") &&
                          !["validee","annule","paye","transfere"]
                          .includes(p.statut)
                          && !(p.type_piece === "facture_fournisseur" && p.statut === "emis" && !p.piece_origine_id)
                          && !(p.type_piece === "avoir_fournisseur" && p.statut === "emis") && (
                          <button onClick={() => handleAnnuler(p)}
                            title="Annuler"
                            className="p-1.5 rounded hover:bg-muted transition-colors
                                       text-muted-foreground hover:text-red-500">
                            <Ban className="h-3.5 w-3.5" />
                          </button>
                        )}
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
            {/* Totaux de la selection courante — filtres compris, pieces
                annulees exclues. Le compte annonce donc ce qui est
                additionne, pas le nombre de lignes affichees. */}
            <tfoot className="sticky bottom-0 bg-muted/95 backdrop-blur-sm
                              border-t-2 border-foreground">
              <tr>
                <td className="px-3 py-2.5 text-xs font-bold uppercase
                               text-muted-foreground" colSpan={6}>
                  Total · {comptable.length} pièce(s)
                  {nbHorsTotal > 0 && (
                    <span className="ml-1 normal-case font-normal">
                      ({detailHorsTotal} — hors total)
                    </span>
                  )}
                </td>
                <td className="px-3 py-2.5 text-right font-bold text-sm">
                  {/* Le vrai chiffre : ce qui est revenu ne compte plus
                      comme une vente. Chaque facture garde son montant,
                      le total le déduit, et le dit. */}
                  {fmt(totalTTC - totalRevenu)}
                  {totalRevenu > 0 && (
                    <p className="text-xs font-normal text-muted-foreground"
                      title={`Total des pièces : ${fmt(totalTTC)}`}>
                      dont −{fmt(totalRevenu)} revenus
                    </p>
                  )}
                </td>
                <td className="px-3 py-2.5 text-right font-bold text-sm text-green-700">
                  {totalPaye > 0 ? fmt(totalPaye) : "—"}
                </td>
                <td className="px-3 py-2.5 text-right font-bold text-sm text-red-600">
                  {totalReste > 0 ? fmt(totalReste) : "—"}
                </td>
                <td />
              </tr>
            </tfoot>
          </table>
        )}
      </div>

      {/* ── Modal nouvelle pièce — contextuelle à l'onglet ── */}
      <ModalNouvellePiece
        ouvert={modalNouv && !simplifie}
        cote={onglet}
        typeImpose={typeImpose}
        onFermer={() => setModalNouv(false)}
        onCree={() => { setModalNouv(false); charger(); }}
      />

      {/* ── Suivi de livraison ── */}
      <ModalLivraison
        pieceId={pieceALivrer?.id ?? null}
        numero={pieceALivrer?.numero}
        cote={onglet}
        onFermer={() => setPieceALivrer(null)}
        onEnregistre={charger}
      />

      {/* ── Aperçu avant impression ── */}
      <ApercuPiece
        pieceId={pieceApercue?.id ?? null}
        numero={pieceApercue?.numero}
        typePiece={pieceApercue?.type_piece}
        onFermer={() => setPieceApercue(null)}
      />

      {/* ── Modal encaissement ── */}
      <ModalAnnulerAchat
        numero={achatAAnnuler?.numero ?? null}
        paye={achatAAnnuler?.total_paye ?? null}
        divers={achatAAnnuler?.tiers_nom === "Fournisseur divers"}
        onRenoncer={() => setAchatAAnnuler(null)}
        onAnnuler={moyen => { if (achatAAnnuler) handleAvoirFournisseur(achatAAnnuler, moyen); }}
      />

      <ModalEncaisser
        ouvert={!!pieceAEncaisser}
        piece={pieceAEncaisser}
        cote={onglet}
        onFermer={() => setPieceAEncaisser(null)}
        onRegle={() => { setPieceAEncaisser(null); charger(); }}
      />

      {/* ── Modal modifier pièce ── */}
      <ModalModifierPiece
        ouvert={!!pieceAModifier}
        piece={pieceAModifier}
        onFermer={() => setPieceAModifier(null)}
        onModifie={() => { setPieceAModifier(null); charger(); }}
      />

      {/* ── Modal validation facture ── */}
      <ModalValiderFacture
        ouvert={!!factureAValider}
        piece={factureAValider}
        onFermer={() => setFactureAValider(null)}
        onValide={() => { setFactureAValider(null); charger(); }}
      />

      <Dialog open={!!avoirARembourser}
        onOpenChange={o => !o && setAvoirARembourser(null)}>
        <DialogContent className="max-w-sm">
          <DialogHeader>
            <DialogTitle>Rembourser l'avoir {avoirARembourser?.numero}</DialogTitle>
          </DialogHeader>
          <div className="space-y-3 pt-2">
            <div className="flex justify-between text-sm px-3 py-2 rounded-md bg-muted">
              <span className="text-muted-foreground">Crédit disponible</span>
              <strong>{fmt(avoirARembourser?.reste ?? 0)}</strong>
            </div>
            <div>
              <Label>Montant remis au client *</Label>
              <MoneyInput value={montantRembours} onChange={setMontantRembours}
                className="mt-1" />
              {/* Le serveur replafonne de toute façon : le front peut
                  afficher un crédit périmé si un autre poste l'a
                  entamé entre-temps. */}
              <p className="text-xs text-muted-foreground mt-1">
                Un montant partiel laisse le solde disponible en avoir.
              </p>
            </div>
            <div>
              <Label>Moyen</Label>
              <Select value={modeRembours}
                onValueChange={v => { if (v) setModeRembours(v); }}>
                <SelectTrigger className="mt-1"><SelectValue /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="especes">Espèces</SelectItem>
                  <SelectItem value="orange_money">Orange Money</SelectItem>
                  <SelectItem value="moov_money">Moov Money</SelectItem>
                </SelectContent>
              </Select>
            </div>
            <p className="text-xs text-muted-foreground">
              L'argent sort de la caisse : une session doit être ouverte.
            </p>
            <div className="flex gap-2 pt-1">
              <Button variant="outline" className="flex-1"
                onClick={() => setAvoirARembourser(null)}>Annuler</Button>
              <Button className="flex-1" onClick={handleRembourserAvoir}
                disabled={remboursEnCours || !montantRembours
                          || parseMontant(montantRembours) <= 0}>
                {remboursEnCours
                  ? <Loader2 className="h-4 w-4 animate-spin" />
                  : "Rembourser"}
              </Button>
            </div>
          </div>
        </DialogContent>
      </Dialog>

      <ModalRetour
        ouvert={!!venteRetour}
        vente={venteRetour}
        modeInitial="remboursement"
        articles={articlesRetour}
        bonSortieActif={bonSortieActif}
        onFermer={fermerRetour}
        onConfirmer={() => { fermerRetour(); charger(); }}
      />
    </div>
  );
}