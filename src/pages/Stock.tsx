import { useState, useEffect, useCallback } from "react";
import { type MouvementStock, genererEtatStockHTML, genererMouvementsHTML } from "@/lib/genererStock";
import { appeler as invoke } from "@/lib/pont";
import {
  AlertTriangle, Package, RefreshCw, Loader2,
  ArrowUpCircle, ClipboardList, X, Printer, History,
} from "lucide-react";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { DEPOT_ACTIF } from "@/App";
import { Input } from "@/components/ui/input";
import { MoneyInput, parseMontant } from "@/components/MoneyInput";
import { Label } from "@/components/ui/label";
import {
  Dialog, DialogContent, DialogHeader, DialogTitle,
} from "@/components/ui/dialog";
import {
  Select, SelectContent, SelectItem, SelectTrigger, SelectValue,
} from "@/components/ui/select";
import { message } from "@tauri-apps/plugin-dialog";
import { Pagination } from "@/components/Pagination";
import { cn } from "@/lib/utils";

const LIMITE = 40;

interface UniteVente {
  id: string; libelle: string; facteur: number;
}
interface StockRow {
  article_id: string;
  article_nom: string;
  unite_base: string;
  /** Conditionnements disponibles — sac de 50 kg, carton de 12… */
  unites?: UniteVente[];
  depot_nom: string;
  depot_id: string;
  quantite: number;
  /** D45 : le seuil de l'article (sinon celui du dossier), et ce qu'il dit. */
  seuil?: number;
  statut?: "rupture" | "alerte" | "ok";
}

interface Fournisseur {
  id: string;
  nom: string;
}

interface PageResult {
  donnees: StockRow[];
  total: number;
  pages: number;
  page: number;
}

function formaterQuantite(q: number, unite: string): string {
  return `${q % 1 === 0 ? q : q.toFixed(2)} ${unite}`;
}


function ModalEntreeStock({
  ouvert, article, onFermer, onConfirmer,
}: {
  ouvert: boolean;
  article: StockRow | null;
  onFermer: () => void;
  onConfirmer: () => void;
}) {
  const [quantite, setQuantite] = useState("");
  const [uniteChoisie, setUniteChoisie] = useState("");

  // Unite retenue pour la saisie. Par defaut la plus petite — c'est
  // celle du stock, donc la conversion est neutre.
  const uniteSel = article?.unites?.find(u => u.id === uniteChoisie)
    ?? article?.unites?.[0];
  const facteurChoisi = uniteSel?.facteur ?? 1;
  const libelleChoisi = uniteSel?.libelle ?? article?.unite_base ?? "";
  const [prixAchat, setPrixAchat] = useState("");
  const [fournisseurs, setFournisseurs] = useState<Fournisseur[]>([]);
  const [fournisseurId, setFournisseurId] = useState("");
  const [chargement, setChargement] = useState(false);

  useEffect(() => {
    if (ouvert) {
      setQuantite(""); setPrixAchat(""); setFournisseurId("");
      invoke<Fournisseur[]>("lire_fournisseurs").then(setFournisseurs).catch(console.error);
    }
  }, [ouvert]);

  async function handleConfirmer() {
    if (!article || !quantite || parseFloat(quantite) <= 0) return;
    setChargement(true);
    try {
      await invoke("enregistrer_entree_stock", {
        articleId: article.article_id,
        depotId: article.depot_id,
        // Le stock est tenu en unite de base : on convertit avant
        // d'envoyer, sinon 10 sacs deviendraient 10 kilos.
        quantite: parseFloat(quantite) * facteurChoisi,
        prixAchat: prixAchat
          ? Math.round(parseMontant(prixAchat) / facteurChoisi)
          : null,
        fournisseurId: fournisseurId && fournisseurId !== "aucun" ? fournisseurId : null,
      });
      onConfirmer();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    } finally {
      setChargement(false);
    }
  }

  return (
    <Dialog open={ouvert} onOpenChange={onFermer}>
      <DialogContent className="max-w-sm">
        <DialogHeader>
          <DialogTitle>Entrée de stock — {article?.article_nom}</DialogTitle>
        </DialogHeader>
        <div className="space-y-3 pt-2">
          <div className="bg-muted rounded-md px-3 py-2 text-sm">
            <span className="text-muted-foreground">Stock actuel : </span>
            <span className={`font-semibold ${(article?.quantite ?? 0) < 0 ? "text-red-500" : ""}`}>
              {article ? formaterQuantite(article.quantite, article.unite_base) : "—"}
            </span>
          </div>
          {/* Le stock est TOUJOURS tenu en unite de base. Mais on
              recoit des sacs, pas des kilos : on saisit dans le
              conditionnement reel et on convertit. */}
          <div>
            <Label>Quantité reçue *</Label>
            <div className="flex gap-2 mt-1">
              <Input type="number" value={quantite}
                onChange={e => setQuantite(e.target.value)}
                placeholder="Ex: 50" autoFocus className="flex-1" />
              {(article?.unites?.length ?? 0) > 1 ? (
                <select value={uniteChoisie}
                  onChange={e => setUniteChoisie(e.target.value)}
                  className="h-9 px-2 text-sm border border-border
                             rounded-md bg-background w-32">
                  {article!.unites!.map(u => (
                    <option key={u.id} value={u.id}>
                      {u.libelle}{u.facteur !== 1 && ` (×${u.facteur})`}
                    </option>
                  ))}
                </select>
              ) : (
                <span className="flex items-center px-3 text-sm
                                 text-muted-foreground">
                  {article?.unite_base}
                </span>
              )}
            </div>
            {quantite && article && (
              <p className="text-xs text-green-600 mt-1">
                Soit {formaterQuantite(
                  parseFloat(quantite) * facteurChoisi, article.unite_base
                )} · stock après : {formaterQuantite(
                  article.quantite + parseFloat(quantite) * facteurChoisi,
                  article.unite_base
                )}
              </p>
            )}
          </div>
          <div>
            <Label>Prix d'achat (F/{libelleChoisi})
              <span className="text-muted-foreground text-xs ml-1">optionnel</span>
            </Label>
            <MoneyInput value={prixAchat} onChange={setPrixAchat}
              placeholder="Prix unitaire" className="mt-1" />
          </div>
          <div>
            <Label>Fournisseur <span className="text-muted-foreground text-xs">optionnel</span></Label>
            <Select value={fournisseurId} onValueChange={v => { if (v) setFournisseurId(v); }}>
              <SelectTrigger className="mt-1">
                <SelectValue placeholder="Aucun">
                  {fournisseurs.find(f => f.id === fournisseurId)?.nom ?? "Aucun"}
                </SelectValue>
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="aucun">Aucun</SelectItem>
                {fournisseurs.map(f => (
                  <SelectItem key={f.id} value={f.id}>{f.nom}</SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <div className="flex gap-2">
            <Button variant="outline" onClick={onFermer} className="flex-1">Annuler</Button>
            <Button onClick={handleConfirmer}
              disabled={!quantite || parseFloat(quantite) <= 0 || chargement}
              className="flex-1">
              {chargement ? <Loader2 className="h-4 w-4 animate-spin" /> : "Enregistrer"}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

function ModalAjustement({
  ouvert, article, onFermer, onConfirmer,
}: {
  ouvert: boolean;
  article: StockRow | null;
  onFermer: () => void;
  onConfirmer: () => void;
}) {
  const [quantiteReelle, setQuantiteReelle] = useState("");
  const [motif, setMotif] = useState("inventaire");
  const [chargement, setChargement] = useState(false);

  useEffect(() => {
    if (ouvert && article) {
      setQuantiteReelle(article.quantite.toString());
      setMotif("inventaire");
    }
  }, [ouvert, article]);

  const ecart = article && quantiteReelle
    ? parseFloat(quantiteReelle) - article.quantite : 0;

  async function handleConfirmer() {
    if (!article || !quantiteReelle || !motif.trim()) return;
    setChargement(true);
    try {
      await invoke("enregistrer_ajustement_inventaire", {
        articleId: article.article_id,
        depotId: article.depot_id,
        quantiteReelle: parseFloat(quantiteReelle),
        motif,
      });
      onConfirmer();
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Erreur", kind: "error" });
    } finally {
      setChargement(false);
    }
  }

  return (
    <Dialog open={ouvert} onOpenChange={onFermer}>
      <DialogContent className="max-w-sm">
        <DialogHeader>
          <DialogTitle>Ajustement — {article?.article_nom}</DialogTitle>
        </DialogHeader>
        <div className="space-y-3 pt-2">
          <div className="grid grid-cols-3 gap-2 text-center text-sm">
            <div className="bg-muted rounded-md p-2">
              <p className="text-xs text-muted-foreground">Théorique</p>
              <p className="font-semibold">
                {article ? formaterQuantite(article.quantite, article.unite_base) : "—"}
              </p>
            </div>
            <div className="bg-muted rounded-md p-2">
              <p className="text-xs text-muted-foreground">Réel compté</p>
              <p className="font-semibold text-primary">
                {quantiteReelle
                  ? formaterQuantite(parseFloat(quantiteReelle), article?.unite_base ?? "")
                  : "—"}
              </p>
            </div>
            <div className={`rounded-md p-2 ${
              ecart > 0 ? "bg-green-50" : ecart < 0 ? "bg-red-50" : "bg-muted"
            }`}>
              <p className="text-xs text-muted-foreground">Écart</p>
              <p className={`font-semibold ${
                ecart > 0 ? "text-green-600" : ecart < 0 ? "text-red-600" : ""
              }`}>
                {ecart !== 0
                  ? `${ecart > 0 ? "+" : ""}${formaterQuantite(ecart, article?.unite_base ?? "")}`
                  : "—"}
              </p>
            </div>
          </div>

          <div>
            <Label>Quantité réellement comptée ({article?.unite_base}) *</Label>
            <Input type="number" value={quantiteReelle}
              onChange={e => setQuantiteReelle(e.target.value)}
              className="mt-1" autoFocus />
          </div>

          <div>
            <Label>Motif *</Label>
            <Select value={motif} onValueChange={v => { if (v) setMotif(v); }}>
              <SelectTrigger className="mt-1">
                <SelectValue>
                  {{
                    inventaire: "Inventaire physique",
                    casse: "Casse / détérioration",
                    vol: "Vol / perte",
                    don: "Don / offert",
                    erreur: "Erreur de saisie",
                    autre: "Autre",
                  }[motif] ?? motif}
                </SelectValue>
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="inventaire">Inventaire physique</SelectItem>
                <SelectItem value="casse">Casse / détérioration</SelectItem>
                <SelectItem value="vol">Vol / perte</SelectItem>
                <SelectItem value="don">Don / offert</SelectItem>
                <SelectItem value="erreur">Erreur de saisie</SelectItem>
                <SelectItem value="autre">Autre</SelectItem>
              </SelectContent>
            </Select>
          </div>

          <div className="flex gap-2">
            <Button variant="outline" onClick={onFermer} className="flex-1">Annuler</Button>
            <Button onClick={handleConfirmer}
              disabled={!quantiteReelle || ecart === 0 || chargement}
              className="flex-1">
              {chargement ? <Loader2 className="h-4 w-4 animate-spin" /> : "Appliquer"}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

/**
 * Historique global des mouvements.
 *
 * Le journal ne montre que la journée : dès le lendemain, un ajustement
 * ou un transfert devient invisible. C'est pourtant l'historique qui
 * permet de comprendre un stock faux — qui a sorti ces 12 sacs, et quand.
 */
function OngletMouvements() {
  const [lignes, setLignes] = useState<MouvementStock[]>([]);
  const [chargement, setChargement] = useState(true);
  const [type, setType] = useState("tous");
  const [recherche, setRecherche] = useState("");
  // Les bornes de date partent au SERVEUR. Sans elles on ramenait les
  // 300 derniers mouvements et on cherchait dedans : un article sorti
  // le mois dernier restait introuvable, sans que rien ne le dise.
  const [debut, setDebut] = useState("");
  const [fin, setFin] = useState("");
  // Grouper par article : le patron cherche « qu'est-il arrivé au sac
  // de ciment ce mois-ci », pas « qu'est-il arrivé à 15h32 » — la liste
  // chronologique melange tous les articles et noie la question.
  const [grouperParArticle, setGrouperParArticle] = useState(false);

  useEffect(() => {
    setChargement(true);
    invoke<MouvementStock[]>("lire_mouvements_stock", {
      typeMouvement: type === "tous" ? null : type,
      dateDebut: debut || null,
      dateFin: fin || null,
      limite: 300,
    })
      .then(setLignes)
      .catch(e => console.error("Erreur mouvements :", e))
      .finally(() => setChargement(false));
  }, [type, debut, fin]);

  const filtrees = lignes.filter(m =>
    !recherche || m.article.toLowerCase().includes(recherche.toLowerCase()));

  // Un groupe par article, dans l'ordre de premiere apparition (la
  // liste source est deja triee par date decroissante : l'article le
  // plus recemment mouvemente arrive donc en tete). A l'interieur d'un
  // groupe, l'ordre chronologique d'origine est conserve.
  const groupes = (() => {
    if (!grouperParArticle) return null;
    const parArticle = new Map<string, MouvementStock[]>();
    for (const m of filtrees) {
      const liste = parArticle.get(m.article);
      if (liste) liste.push(m); else parArticle.set(m.article, [m]);
    }
    return Array.from(parArticle.entries()).map(([article, mouvements]) => ({
      article,
      mouvements,
      net: mouvements.reduce((s, m) => s + (m.entrant ? m.quantite : -m.quantite), 0),
      unite: mouvements[0]?.unite_base ?? "",
    }));
  })();

  if (chargement) {
    return (
      <div className="flex items-center justify-center py-12">
        <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
      </div>
    );
  }

  return (
    <div>
      <div className="flex items-center gap-2 mb-4 flex-wrap">
        <Input value={recherche} onChange={e => setRecherche(e.target.value)}
          placeholder="Rechercher un article..." className="h-8 text-sm w-48" />
        <button
          onClick={() => setGrouperParArticle(!grouperParArticle)}
          className={cn(
            "flex items-center gap-1.5 px-3 py-1.5 rounded-md border text-xs font-medium transition-colors h-8",
            grouperParArticle
              ? "border-primary bg-primary/5 text-primary"
              : "border-border text-muted-foreground hover:bg-muted"
          )}
        >
          Grouper par article
        </button>
        <Button variant="outline" size="sm" className="h-8"
          disabled={filtrees.length === 0}
          onClick={() => invoke("imprimer_facture", {
            // On imprime CE QUI EST AFFICHÉ, filtres compris : la liste
            // sert à justifier un écart sur un article précis.
            html: genererMouvementsHTML(filtrees, { type, recherche, debut, fin, groupe: grouperParArticle }),
            nomFichier: `mouvements_${new Date().toISOString().slice(0,10)}.html`,
          }).catch(e => message(`Erreur : ${e}`,
            { title: "Impression", kind: "error" }))}>
          <Printer className="h-4 w-4 mr-2" /> Imprimer
        </Button>
        <Select value={type} onValueChange={v => { if (v) setType(v); }}>
          <SelectTrigger className="h-8 text-sm w-44"><SelectValue /></SelectTrigger>
          <SelectContent>
            <SelectItem value="tous">Tous les types</SelectItem>
            <SelectItem value="achat">Achat facturé</SelectItem>
            <SelectItem value="entree">Entrée</SelectItem>
            <SelectItem value="vente">Vente</SelectItem>
            <SelectItem value="retour">Retour client</SelectItem>
            <SelectItem value="retour_fournisseur">Retour fournisseur</SelectItem>
            <SelectItem value="echange">Échange</SelectItem>
            <SelectItem value="ajustement">Ajustement</SelectItem>
            <SelectItem value="transfert">Transfert</SelectItem>
          </SelectContent>
        </Select>
        <div className="flex items-center gap-1">
          <Label className="text-xs text-muted-foreground">Du</Label>
          <Input type="date" value={debut} className="h-8 w-36 text-sm"
            onChange={e => setDebut(e.target.value)} />
          <Label className="text-xs text-muted-foreground">au</Label>
          <Input type="date" value={fin} className="h-8 w-36 text-sm"
            onChange={e => setFin(e.target.value)} />
          {(debut || fin) && (
            <Button variant="ghost" size="sm" className="h-8 px-2 text-xs"
              onClick={() => { setDebut(""); setFin(""); }}>
              Effacer
            </Button>
          )}
        </div>
        <span className="text-xs text-muted-foreground ml-auto">
          {filtrees.length} mouvement(s)
          {debut || fin ? " sur la période" : " · 300 plus récents"}
        </span>
      </div>

      {filtrees.length === 0 ? (
        <p className="text-sm text-muted-foreground py-8 text-center">
          Aucun mouvement.
        </p>
      ) : (
        <div className="border border-border rounded-lg overflow-hidden">
          <table className="w-full text-sm">
            <thead className="bg-muted/50 border-b border-border">
              <tr>
                <th className="text-left px-3 py-2 font-medium">Date</th>
                <th className="text-left px-3 py-2 font-medium">Type</th>
                {!grouperParArticle && <th className="text-left px-3 py-2 font-medium">Article</th>}
                <th className="text-left px-3 py-2 font-medium">Magasin</th>
                <th className="text-left px-3 py-2 font-medium">Motif</th>
                <th className="text-left px-3 py-2 font-medium">Facture</th>
                <th className="text-right px-3 py-2 font-medium">Qté</th>
              </tr>
            </thead>
            {groupes ? groupes.map((g) => (
              <tbody key={g.article} className="divide-y divide-border">
                {/* L'entete du groupe porte le solde net : ce que le
                    magasin a vraiment gagne ou perdu sur cet article, sur
                    la periode — la somme signee, pas juste un compte de
                    lignes. */}
                <tr className="bg-muted/70">
                  <td colSpan={6} className="px-3 py-1.5 font-semibold text-xs">
                    {g.article}
                    <span className="ml-2 font-normal text-muted-foreground">
                      {g.mouvements.length} mouvement{g.mouvements.length > 1 ? "s" : ""} · net{" "}
                      <span className={g.net >= 0 ? "text-green-700" : "text-red-700"}>
                        {g.net >= 0 ? "+" : ""}{g.net % 1 === 0 ? g.net : g.net.toFixed(2)} {g.unite}
                      </span>
                    </span>
                  </td>
                </tr>
                {g.mouvements.map((m, i) => (
                  <tr key={i} className="hover:bg-muted/30">
                    <td className="px-3 py-2 text-xs text-muted-foreground
                                   whitespace-nowrap">
                      {new Date(m.date).toLocaleString("fr-ML", {
                        day: "2-digit", month: "2-digit", year: "2-digit",
                        hour: "2-digit", minute: "2-digit",
                      })}
                    </td>
                    <td className="px-3 py-2 text-xs">{m.libelle}</td>
                    <td className="px-3 py-2 text-xs">{m.depot}</td>
                    <td className="px-3 py-2 text-xs text-muted-foreground">
                      {m.motif || m.fournisseur || "—"}
                    </td>
                    <td className="px-3 py-2 text-xs font-mono text-muted-foreground">
                      {m.numero_facture || "—"}
                    </td>
                    <td className={cn("px-3 py-2 text-right font-semibold",
                      m.entrant ? "text-green-700" : "text-red-700")}>
                      {m.entrant ? "+" : "−"} {m.quantite % 1 === 0
                        ? m.quantite : m.quantite.toFixed(2)} {m.unite_base}
                    </td>
                  </tr>
                ))}
              </tbody>
            )) : (
            <tbody className="divide-y divide-border">
              {filtrees.map((m, i) => (
                <tr key={i} className="hover:bg-muted/30">
                  <td className="px-3 py-2 text-xs text-muted-foreground
                                 whitespace-nowrap">
                    {new Date(m.date).toLocaleString("fr-ML", {
                      day: "2-digit", month: "2-digit", year: "2-digit",
                      hour: "2-digit", minute: "2-digit",
                    })}
                  </td>
                  <td className="px-3 py-2 text-xs">{m.libelle}</td>
                  <td className="px-3 py-2 font-medium">{m.article}</td>
                  <td className="px-3 py-2 text-xs">{m.depot}</td>
                  <td className="px-3 py-2 text-xs text-muted-foreground">
                    {m.motif || m.fournisseur || "—"}
                  </td>
                  <td className="px-3 py-2 text-xs font-mono text-muted-foreground">
                    {m.numero_facture || "—"}
                  </td>
                  {/* Le signe porte le sens : ajustement et transfert
                      vont dans les deux sens selon le cas. */}
                  <td className={cn("px-3 py-2 text-right font-semibold",
                    m.entrant ? "text-green-700" : "text-red-700")}>
                    {m.entrant ? "+" : "−"} {m.quantite % 1 === 0
                      ? m.quantite : m.quantite.toFixed(2)} {m.unite_base}
                  </td>
                </tr>
              ))}
            </tbody>
            )}
          </table>
        </div>
      )}
    </div>
  );
}

export function Stock({ onHistorique }: {
  /** Absent sans `journal:lire` : pas de bouton. */
  onHistorique?: (articleId: string, nom: string) => void;
} = {}) {
  const [resultat, setResultat] = useState<PageResult>({
    donnees: [], total: 0, pages: 0, page: 0,
  });
  const [chargement, setChargement] = useState(true);
  const [page, setPage] = useState(0);
  const [recherche, setRecherche] = useState("");
  const [aRegulariserSeulement, setARegulariserSeulement] = useState(false);
  // D36 : les articles qui ne suivent pas leur stock sont hors de cette
  // liste ; ce filtre les nomme (sans chiffres : on ne les compte pas).
  const [voirNonSuivis, setVoirNonSuivis] = useState(false);
  const [nonSuivis, setNonSuivis] = useState<{ id: string; nom: string; unite_base: string }[] | null>(null);
  useEffect(() => {
    if (!voirNonSuivis) return;
    invoke<{ id: string; nom: string; unite_base: string; gere_en_stock?: boolean }[]>("lire_articles_complets")
      .then(a => setNonSuivis(a.filter(x => x.gere_en_stock === false)))
      .catch(e => { console.error("Articles non suivis :", e); setNonSuivis([]); });
  }, [voirNonSuivis]);
  const [articleEntree, setArticleEntree] = useState<StockRow | null>(null);
  const [articleAjustement, setArticleAjustement] = useState<StockRow | null>(null);
  const [onglet, setOnglet] = useState<"stock" | "mouvements">("stock");

  const charger = useCallback(async (p: number) => {
    setChargement(true);
    try {
      const data = await invoke<PageResult>("lire_stocks_pagines", {
        page: p,
        limite: LIMITE,
        recherche: recherche || null,
        aRegulariserSeulement,
        categorieId: null,
      });
      setResultat(data);
    } catch (e) {
      console.error("Erreur stock :", e);
    } finally {
      setChargement(false);
    }
  }, [recherche, aRegulariserSeulement]);

  useEffect(() => { setPage(0); charger(0); }, [recherche, aRegulariserSeulement]);
  useEffect(() => { charger(page); }, [page]);

  const nbRegulariser = resultat.donnees.filter(s => s.quantite < 0).length;

  async function handleApresOperation(type: "entree" | "ajustement") {
    if (type === "entree") setArticleEntree(null);
    else setArticleAjustement(null);
    await charger(page);
    await message("Opération enregistrée", { title: "Succès", kind: "info" });
  }

  // L'etat du stock est un document qu'on emporte pour l'inventaire :
  // on coche a la main dans la colonne « Compté », puis on ajuste.
  async function imprimerEtat() {
    try {
      const d = await invoke<any>("lire_etat_stock", {
        depotId: DEPOT_ACTIF, avecZero: false,
      });
      await invoke("imprimer_facture", {
        html: genererEtatStockHTML(d),
        nomFichier: `etat_stock_${new Date().toISOString().slice(0,10)}.html`,
      });
    } catch (e) {
      await message(`Erreur : ${e}`, { title: "Impression", kind: "error" });
    }
  }

  return (
    <div className="flex-1 overflow-auto p-6">
      <div className="flex items-center justify-between mb-6">
        <h1 className="text-2xl font-semibold">Stock</h1>
        <div className="flex gap-2">
          <Button variant="outline" size="sm" onClick={() => charger(page)}>
            <RefreshCw className="h-4 w-4 mr-2" /> Actualiser
          </Button>
          <Button variant="outline" size="sm" onClick={imprimerEtat}>
            <Printer className="h-4 w-4 mr-2" /> État du stock
          </Button>
        </div>
      </div>

      {/* Onglets */}
      <div className="flex gap-1 border-b border-border mb-4">
        {([
          { k: "stock", l: "État du stock" },
          { k: "mouvements", l: "Mouvements" },
        ] as const).map(o => (
          <button key={o.k} onClick={() => setOnglet(o.k)}
            className={cn(
              "px-4 py-2 text-sm font-medium border-b-2 -mb-px transition-colors",
              onglet === o.k
                ? "border-primary text-primary"
                : "border-transparent text-muted-foreground hover:text-foreground")}>
            {o.l}
          </button>
        ))}
      </div>

      {onglet === "mouvements" ? <OngletMouvements /> : <>

      {/* Filtres */}
      <div className="flex items-center gap-2 mb-4 flex-wrap">
        <Input value={recherche} onChange={e => setRecherche(e.target.value)}
          placeholder="Rechercher un article..."
          className="h-8 text-sm w-48" />

        <button
          onClick={() => setARegulariserSeulement(!aRegulariserSeulement)}
          className={cn(
            "flex items-center gap-1.5 px-3 py-1.5 rounded-md border text-xs font-medium transition-colors",
            aRegulariserSeulement
              ? "border-red-400 bg-red-50 text-red-700"
              : "border-border text-muted-foreground hover:bg-muted"
          )}
        >
          <AlertTriangle className="h-3 w-3" />
          À régulariser {nbRegulariser > 0 && `(${nbRegulariser})`}
        </button>

        <button
          onClick={() => setVoirNonSuivis(v => !v)}
          className={cn(
            "flex items-center gap-1.5 px-3 py-1.5 rounded-md border text-xs font-medium transition-colors",
            voirNonSuivis
              ? "border-violet-400 bg-violet-50 text-violet-700"
              : "border-border text-muted-foreground hover:bg-muted"
          )}
        >
          Non suivis
        </button>

        {(recherche || aRegulariserSeulement || voirNonSuivis) && (
          <Button variant="ghost" size="sm" className="h-8 text-xs"
            onClick={() => { setRecherche(""); setARegulariserSeulement(false); setVoirNonSuivis(false); }}>
            <X className="h-3 w-3 mr-1" /> Réinitialiser
          </Button>
        )}
      </div>

      {voirNonSuivis ? (
        <Card>
          <CardHeader className="pb-3">
            <CardTitle className="text-sm">Articles dont le stock n'est pas suivi</CardTitle>
            <p className="text-xs text-muted-foreground">
              Vendus sans compter, jamais à découvert. Pour suivre leur stock :
              Paramètres → Articles.
            </p>
          </CardHeader>
          <CardContent className="p-0">
            {nonSuivis === null ? (
              <div className="flex justify-center py-8"><Loader2 className="h-5 w-5 animate-spin text-muted-foreground" /></div>
            ) : nonSuivis.length === 0 ? (
              <p className="text-sm text-muted-foreground text-center py-8">Tous les articles suivent leur stock</p>
            ) : (
              <div className="divide-y divide-border">
                {nonSuivis
                  .filter(a => !recherche || a.nom.toLowerCase().includes(recherche.toLowerCase()))
                  .map(a => (
                    <div key={a.id} data-testid="article-non-suivi" className="py-2.5 px-4 text-sm">
                      {a.nom} <span className="text-xs text-muted-foreground">· {a.unite_base}</span>
                    </div>
                  ))}
              </div>
            )}
          </CardContent>
        </Card>
      ) : chargement ? (
        <div className="flex items-center justify-center py-12">
          <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
        </div>
      ) : (
        <Card>
          <CardHeader className="pb-3">
            <CardTitle className="text-sm flex items-center gap-2">
              <Package className="h-4 w-4" />
              {resultat.total} articles
            </CardTitle>
          </CardHeader>
          <CardContent className="p-0">
            {resultat.donnees.length === 0 ? (
              <p className="text-sm text-muted-foreground text-center py-8">
                Aucun article
              </p>
            ) : (
              <>
                <div className="divide-y divide-border">
                  {resultat.donnees.map(s => (
                    <div key={s.article_id}
                      className="flex items-center justify-between py-2.5 px-4 hover:bg-muted/40 transition-colors group">
                      <div>
                        <p className="text-sm font-medium">{s.article_nom}</p>
                        <p className="text-xs text-muted-foreground">{s.depot_nom}</p>
                      </div>
                      <div className="flex items-center gap-2">
                        {/* D45 : le seuil de l'article (sinon celui du
                            dossier), le même que le tableau de bord —
                            avant, 10 ici et 5 là-bas. */}
                        <Badge
                          variant={s.quantite < 0 ? "destructive"
                            : s.statut === "alerte" ? "outline" : "secondary"}
                          className={s.statut === "alerte"
                            ? "text-orange-800 border-orange-400" : ""}
                          title={s.statut === "alerte" ? `Sous le seuil d'alerte (${s.seuil})` : undefined}
                        >
                          {formaterQuantite(s.quantite, s.unite_base)}
                        </Badge>
                        <div className="opacity-0 group-hover:opacity-100 transition-opacity flex gap-1">
                          <Button size="sm" variant="ghost"
                            onClick={() => setArticleEntree(s)}
                            className="h-7 text-xs px-2">
                            <ArrowUpCircle className="h-3 w-3 mr-1" /> Entrée
                          </Button>
                          <Button size="sm" variant="ghost"
                            onClick={() => setArticleAjustement(s)}
                            className="h-7 text-xs px-2">
                            <ClipboardList className="h-3 w-3 mr-1" /> Ajuster
                          </Button>
                          {onHistorique && (
                            <Button size="sm" variant="ghost"
                              onClick={() => onHistorique(s.article_id, s.article_nom)}
                              className="h-7 text-xs px-2">
                              <History className="h-3 w-3 mr-1" /> Historique
                            </Button>
                          )}
                        </div>
                      </div>
                    </div>
                  ))}
                </div>
                <Pagination
                  page={page}
                  total={resultat.total}
                  limite={LIMITE}
                  onChanger={p => { setPage(p); window.scrollTo(0, 0); }}
                />
              </>
            )}
          </CardContent>
        </Card>
      )}

      </>}

      <ModalEntreeStock
        ouvert={articleEntree !== null}
        article={articleEntree}
        onFermer={() => setArticleEntree(null)}
        onConfirmer={() => handleApresOperation("entree")}
      />
      <ModalAjustement
        ouvert={articleAjustement !== null}
        article={articleAjustement}
        onFermer={() => setArticleAjustement(null)}
        onConfirmer={() => handleApresOperation("ajustement")}
      />
    </div>
  );
}
