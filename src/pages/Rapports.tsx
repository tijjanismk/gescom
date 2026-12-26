import { useState, useEffect, useCallback, useRef } from "react";
import {
  type MoisCA, type ClientRapport, type ArticleRapport, type StockRapport, type TVARapport, type CreanceRapport,
  fmt, creancesDuMois, nomMois, avisStockNegatif,
  genererRapportCAHTML, genererRapportClientsHTML, genererRapportArticlesHTML, genererRapportStockHTML, genererRapportCreancesHTML, genererRapportTVAHTML,
} from "@/lib/genererRapports";
import { appeler as invoke } from "@/lib/pont";
import { useSimplifie } from "@/lib/edition";
import {
  TrendingUp, Users, Package, FileText,
  Loader2, Printer, Download, RefreshCw,
  BarChart2, AlertTriangle, BookOpen,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { JournauxComptables } from "@/components/JournauxComptables";
import { EchecLecture } from "@/components/EchecLecture";
import { creerTour } from "@/lib/reponse";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { message } from "@tauri-apps/plugin-dialog";
import { appeler as tauriInvoke } from "@/lib/pont";

function debutMois() {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth()+1).padStart(2,"0")}-01T00:00:00`;
}
function aujourd_hui() {
  return new Date().toISOString().slice(0, 10) + "T23:59:59";
}

// =====================================================================
//  Export Excel via SheetJS
// =====================================================================

async function exporterExcel(
  feuilles: { nom: string; donnees: any[] }[],
  nomFichier: string,
) {
  try {
    const XLSX = await import("xlsx");
    const wb = XLSX.utils.book_new();
    for (const { nom, donnees } of feuilles) {
      const ws = XLSX.utils.json_to_sheet(donnees);
      XLSX.utils.book_append_sheet(wb, ws, nom);
    }
    XLSX.writeFile(wb, nomFichier);
  } catch (e) {
    await message(`Erreur export : ${e}`, { title: "Erreur", kind: "error" });
  }
}

// =====================================================================
//  Impression HTML
// =====================================================================

async function imprimerRapport(html: string, nom: string) {
  try {
    await tauriInvoke("imprimer_facture", { html, nomFichier: `${nom}.html` });
  } catch (e) {
    await message(`Erreur impression : ${e}`, { title: "Erreur", kind: "error" });
  }
}

// =====================================================================
//  Onglets
// =====================================================================

const ONGLETS = [
  { key: "ca",       label: "CA mensuel",   icone: BarChart2     },
  { key: "clients",  label: "Top clients",  icone: Users         },
  { key: "articles", label: "Top articles", icone: Package       },
  { key: "stock",    label: "Stock",        icone: FileText      },
  { key: "creances", label: "Créances",     icone: AlertTriangle },
  { key: "tva",      label: "TVA",          icone: TrendingUp    },
  // v3, E-3 (D23) : les journaux pour le comptable, et leur export.
  { key: "journaux", label: "Journaux comptables", icone: BookOpen },
];

// =====================================================================
//  Page Rapports
// =====================================================================

export function Rapports() {
  const [onglet, setOnglet] = useState("ca");
  const simplifie = useSimplifie();
  const [dateDebut, setDateDebut] = useState(debutMois().slice(0, 10));
  const [dateFin, setDateFin] = useState(aujourd_hui().slice(0, 10));
  const [chargement, setChargement] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);
  // La période des chiffres AFFICHÉS : c'est elle qui s'imprime, pas celle
  // des deux champs, qui a pu changer depuis (H6).
  const [lue, setLue] = useState({ debut: dateDebut, fin: dateFin });
  const tour = useRef(creerTour()).current;

  // Données
  const [moisCA, setMoisCA] = useState<MoisCA[]>([]);
  const voitSalaires = moisCA.some(m => typeof m.salaires === "number");
  const [topClients, setTopClients] = useState<ClientRapport[]>([]);
  const [topArticles, setTopArticles] = useState<ArticleRapport[]>([]);
  const [stock, setStock] = useState<StockRapport[]>([]);
  const [creances, setCreances] = useState<CreanceRapport | null>(null);
  const [tva, setTva] = useState<TVARapport | null>(null);
  // La colonne « TVA des retours », seulement si la période en a (D53).
  const avecRetoursTva = !!tva?.par_taux.some(t => t.nb_retours > 0);

  const charger = useCallback(async () => {
    const estLaDerniere = tour();
    setChargement(true);
    setErreur(null);
    const dd = dateDebut + "T00:00:00";
    const df = dateFin + "T23:59:59";
    // Une réponse en retard n'écrit rien : ses chiffres sont d'une autre
    // période, ou d'un autre onglet.
    const poser = <T,>(ecrire: (v: T) => void, v: T) => {
      if (!estLaDerniere()) return;
      ecrire(v);
      setLue({ debut: dateDebut, fin: dateFin });
    };
    try {
      switch (onglet) {
        case "ca":
          poser(setMoisCA, await invoke<MoisCA[]>("lire_rapport_ca_mensuel", { nbMois: 12 }));
          break;
        case "clients":
          poser(setTopClients, await invoke<ClientRapport[]>("lire_rapport_top_clients", {
            dateDebut: dd, dateFin: df, limite: 30,
          }));
          break;
        case "articles":
          poser(setTopArticles, await invoke<ArticleRapport[]>("lire_rapport_top_articles", {
            dateDebut: dd, dateFin: df, limite: 30,
          }));
          break;
        case "stock":
          poser(setStock, await invoke<StockRapport[]>("lire_rapport_stock"));
          break;
        case "creances":
          poser(setCreances, await invoke<CreanceRapport>("lire_rapport_creances"));
          break;
        case "tva":
          poser(setTva, await invoke<TVARapport>("lire_rapport_tva", {
            dateDebut: dd, dateFin: df,
          }));
          break;
      }
    } catch (e) {
      console.error("Erreur rapport :", e);
      if (estLaDerniere()) setErreur(String(e));
    } finally { if (estLaDerniere()) setChargement(false); }
  }, [onglet, dateDebut, dateFin, tour]);

  useEffect(() => { charger(); }, [charger]);

  // ---- Actions export ----

  async function handleImprimerCA() {
    await imprimerRapport(genererRapportCAHTML(moisCA, voitSalaires), "rapport_ca_mensuel");
  }

  async function handleExcelCA() {
    await exporterExcel([{
      nom: "CA mensuel",
      donnees: moisCA.map(m => ({
        "Mois": nomMois(m.mois),
        "Nb ventes": m.nb_ventes,
        "CA (F)": m.ca,
        "Encaissé (F)": m.encaisse,
        "Créances (F)": creancesDuMois(m),
        ...(voitSalaires ? { "Salaires (F)": m.salaires ?? 0, "Après salaires (F)": m.apres_salaires ?? 0 } : {}),
      }))
    }], "rapport_ca_mensuel.xlsx");
  }

  async function handleImprimerClients() {
    await imprimerRapport(genererRapportClientsHTML(topClients, lue.debut, lue.fin), "rapport_clients");
  }

  async function handleExcelClients() {
    await exporterExcel([{
      nom: "Top clients",
      donnees: topClients.map((c, i) => ({
        "Rang": i+1, "Nom": c.nom, "Code": c.code,
        "Téléphone": c.telephone ?? "",
        "Nb ventes": c.nb_ventes,
        "CA (F)": c.ca, "Créances (F)": c.creances,
      }))
    }], "rapport_clients.xlsx");
  }

  async function handleImprimerArticles() {
    await imprimerRapport(genererRapportArticlesHTML(topArticles, lue.debut, lue.fin), "rapport_articles");
  }

  async function handleExcelArticles() {
    await exporterExcel([{
      nom: "Top articles",
      donnees: topArticles.map((a, i) => ({
        "Rang": i+1, "Article": a.nom, "Unité": a.unite,
        "Qté vendue": a.qte_vendue, "Nb ventes": a.nb_ventes,
        "CA (F)": a.ca, "Marge (F)": a.marge,
      }))
    }], "rapport_articles.xlsx");
  }

  async function handleImprimerStock() {
    await imprimerRapport(genererRapportStockHTML(stock), "rapport_stock");
  }

  async function handleExcelStock() {
    await exporterExcel([{
      nom: "Stock",
      donnees: stock.map(a => ({
        "Article": a.nom, "Magasin": a.depot, "Quantité": a.quantite,
        "Unité": a.unite, "Prix achat (F)": a.prix_achat,
        "Valeur stock (F)": a.valeur_stock, "Statut": a.statut,
      }))
    }], "rapport_stock.xlsx");
  }

  // ---- Render ----

  const hasPeriode = ["clients", "articles"].includes(onglet);

  return (
    <div className="flex-1 flex flex-col overflow-hidden">

      {/* En-tête */}
      <div className="px-6 pt-5 pb-4 border-b border-border bg-card shrink-0">
        <div className="flex items-center justify-between mb-4">
          <h1 className="text-xl font-semibold">Rapports</h1>
          <Button size="sm" variant="outline" onClick={charger}>
            <RefreshCw className="h-3.5 w-3.5 mr-1" /> Actualiser
          </Button>
        </div>

        {/* Onglets */}
        <div className="flex gap-1 flex-wrap">
          {ONGLETS.filter(o => !(simplifie && o.key === "tva")).map(o => {
            const Icone = o.icone;
            return (
              <button key={o.key} onClick={() => setOnglet(o.key)}
                className={`flex items-center gap-2 px-4 py-2 text-sm font-medium
                            rounded-lg transition-colors ${
                  onglet === o.key
                    ? "bg-primary text-primary-foreground"
                    : "text-muted-foreground hover:bg-muted"
                }`}>
                <Icone className="h-4 w-4" />{o.label}
              </button>
            );
          })}
        </div>

        {/* Filtre période */}
        {hasPeriode && (
          <div className="flex items-center gap-3 mt-3">
            <Label className="text-xs shrink-0">Période</Label>
            <Input type="date" value={dateDebut}
              onChange={e => setDateDebut(e.target.value)}
              className="h-7 text-xs w-32" />
            <span className="text-xs text-muted-foreground">→</span>
            <Input type="date" value={dateFin}
              onChange={e => setDateFin(e.target.value)}
              className="h-7 text-xs w-32" />
          </div>
        )}
      </div>

      {/* Contenu */}
      <div className="flex-1 overflow-auto p-6">
        {chargement ? (
          <div className="flex justify-center py-16">
            <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
          </div>
        ) : erreur ? (
          <EchecLecture quoi={`Rapport « ${ONGLETS.find(o => o.key === onglet)?.label ?? ""} »`}
            erreur={erreur} onReessayer={charger} />
        ) : (
          <>

            {/* ---- CA mensuel ---- */}
            {onglet === "ca" && (
              <div className="space-y-4">
                <div className="flex gap-2">
                  <Button size="sm" variant="outline" onClick={handleImprimerCA}>
                    <Printer className="h-3.5 w-3.5 mr-1.5" /> Imprimer
                  </Button>
                  <Button size="sm" variant="outline" onClick={handleExcelCA}>
                    <Download className="h-3.5 w-3.5 mr-1.5" /> Excel
                  </Button>
                </div>
                {/* Mini graphe barres */}
                {moisCA.length > 0 && (
                  <div className="bg-card border border-border rounded-xl p-4">
                    <div className="flex items-end gap-1 h-32 mb-2">
                      {[...moisCA].reverse().map((m, i) => {
                        const maxCA = Math.max(...moisCA.map(x => x.ca), 1);
                        const h = Math.round((m.ca / maxCA) * 100);
                        return (
                          <div key={i} className="flex-1 flex flex-col items-center gap-1 group">
                            <div className="w-full bg-primary/80 hover:bg-primary rounded-sm transition-all"
                              style={{ height: `${Math.max(h, 2)}%` }}
                              title={`${nomMois(m.mois)}\n${fmt(m.ca)}`} />
                            <span className="text-[9px] text-muted-foreground rotate-45 origin-left">
                              {m.mois.slice(5)}
                            </span>
                          </div>
                        );
                      })}
                    </div>
                  </div>
                )}
                <div className="border border-border rounded-xl overflow-hidden">
                  <table className="w-full text-sm">
                    <thead className="bg-muted text-xs">
                      <tr>
                        <th className="text-left px-4 py-2.5">Mois</th>
                        <th className="text-right px-4 py-2.5">Ventes</th>
                        <th className="text-right px-4 py-2.5">CA</th>
                        <th className="text-right px-4 py-2.5">Encaissé</th>
                        <th className="text-right px-4 py-2.5">Créances</th>
                        {voitSalaires && <th className="text-right px-4 py-2.5">Salaires</th>}
                        {voitSalaires && <th className="text-right px-4 py-2.5">Après salaires</th>}
                      </tr>
                    </thead>
                    <tbody>
                      {moisCA.map((m, i) => (
                        <tr key={i} className={`border-t border-border ${i % 2 === 1 ? "bg-muted/20" : ""}`}>
                          <td className="px-4 py-2 font-medium capitalize">{nomMois(m.mois)}</td>
                          <td className="px-4 py-2 text-right text-muted-foreground">{m.nb_ventes}</td>
                          <td className="px-4 py-2 text-right font-semibold">{fmt(m.ca)}</td>
                          <td className="px-4 py-2 text-right text-green-600">{fmt(m.encaisse)}</td>
                          <td className="px-4 py-2 text-right text-orange-800">
                            {creancesDuMois(m) > 0 ? fmt(creancesDuMois(m)) : "—"}
                          </td>
                          {voitSalaires && (
                            <td className="px-4 py-2 text-right text-muted-foreground" data-testid="salaires-mois">
                              {m.salaires ? fmt(m.salaires) : "—"}
                            </td>
                          )}
                          {voitSalaires && (
                            <td className={`px-4 py-2 text-right font-semibold ${(m.apres_salaires ?? 0) < 0 ? "text-red-600" : ""}`} data-testid="apres-salaires">
                              {fmt(m.apres_salaires ?? 0)}
                            </td>
                          )}
                        </tr>
                      ))}
                    </tbody>
                    <tfoot className="border-t-2 border-border bg-muted/50">
                      <tr>
                        <td className="px-4 py-2 font-bold">Total</td>
                        <td className="px-4 py-2 text-right font-medium">
                          {moisCA.reduce((s, m) => s + m.nb_ventes, 0)}
                        </td>
                        <td className="px-4 py-2 text-right font-bold">
                          {fmt(moisCA.reduce((s, m) => s + m.ca, 0))}
                        </td>
                        <td className="px-4 py-2 text-right font-bold text-green-600">
                          {fmt(moisCA.reduce((s, m) => s + m.encaisse, 0))}
                        </td>
                        <td className="px-4 py-2 text-right font-bold text-orange-800">
                          {fmt(moisCA.reduce((s, m) => s + creancesDuMois(m), 0))}
                        </td>
                        {voitSalaires && (
                          <td className="px-4 py-2 text-right font-bold">
                            {fmt(moisCA.reduce((s, m) => s + (m.salaires ?? 0), 0))}
                          </td>
                        )}
                        {voitSalaires && (
                          <td className="px-4 py-2 text-right font-bold">
                            {fmt(moisCA.reduce((s, m) => s + (m.apres_salaires ?? 0), 0))}
                          </td>
                        )}
                      </tr>
                    </tfoot>
                  </table>
                </div>
              </div>
            )}

            {/* ---- Top clients ---- */}
            {onglet === "clients" && (
              <div className="space-y-4">
                <div className="flex gap-2">
                  <Button size="sm" variant="outline" onClick={handleImprimerClients}>
                    <Printer className="h-3.5 w-3.5 mr-1.5" /> Imprimer
                  </Button>
                  <Button size="sm" variant="outline" onClick={handleExcelClients}>
                    <Download className="h-3.5 w-3.5 mr-1.5" /> Excel
                  </Button>
                </div>
                <div className="border border-border rounded-xl overflow-hidden">
                  <table className="w-full text-sm">
                    <thead className="bg-muted text-xs">
                      <tr>
                        <th className="text-left px-4 py-2.5 w-8">#</th>
                        <th className="text-left px-4 py-2.5">Client</th>
                        <th className="text-left px-3 py-2.5">Téléphone</th>
                        <th className="text-right px-4 py-2.5">Ventes</th>
                        <th className="text-right px-4 py-2.5">CA</th>
                        <th className="text-right px-4 py-2.5">Créances</th>
                      </tr>
                    </thead>
                    <tbody>
                      {topClients.map((c, i) => (
                        <tr key={c.id}
                          className={`border-t border-border ${i % 2 === 1 ? "bg-muted/20" : ""}`}>
                          <td className="px-4 py-2 text-muted-foreground font-mono text-xs">
                            {i+1}
                          </td>
                          <td className="px-4 py-2">
                            <p className="font-medium">{c.nom}</p>
                            <p className="text-xs text-muted-foreground">{c.code}</p>
                          </td>
                          <td className="px-3 py-2 text-xs text-muted-foreground">
                            {c.telephone ?? "—"}
                          </td>
                          <td className="px-4 py-2 text-right">{c.nb_ventes}</td>
                          <td className="px-4 py-2 text-right font-semibold">{fmt(c.ca)}</td>
                          <td className={`px-4 py-2 text-right ${c.creances > 0 ? "text-orange-800 font-medium" : "text-muted-foreground"}`}>
                            {c.creances > 0 ? fmt(c.creances) : "—"}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            )}

            {/* ---- Top articles ---- */}
            {onglet === "articles" && (
              <div className="space-y-4">
                <div className="flex gap-2">
                  <Button size="sm" variant="outline" onClick={handleImprimerArticles}>
                    <Printer className="h-3.5 w-3.5 mr-1.5" /> Imprimer
                  </Button>
                  <Button size="sm" variant="outline" onClick={handleExcelArticles}>
                    <Download className="h-3.5 w-3.5 mr-1.5" /> Excel
                  </Button>
                </div>
                <div className="border border-border rounded-xl overflow-hidden">
                  <table className="w-full text-sm">
                    <thead className="bg-muted text-xs">
                      <tr>
                        <th className="text-left px-4 py-2.5 w-8">#</th>
                        <th className="text-left px-4 py-2.5">Article</th>
                        <th className="text-right px-4 py-2.5">Qté vendue</th>
                        <th className="text-right px-4 py-2.5">Ventes</th>
                        <th className="text-right px-4 py-2.5">CA</th>
                        <th className="text-right px-4 py-2.5">Marge</th>
                      </tr>
                    </thead>
                    <tbody>
                      {topArticles.map((a, i) => (
                        <tr key={a.id}
                          className={`border-t border-border ${i % 2 === 1 ? "bg-muted/20" : ""}`}>
                          <td className="px-4 py-2 text-muted-foreground font-mono text-xs">
                            {i+1}
                          </td>
                          <td className="px-4 py-2 font-medium">{a.nom}</td>
                          <td className="px-4 py-2 text-right text-muted-foreground">
                            {a.qte_vendue % 1 === 0 ? a.qte_vendue : a.qte_vendue.toFixed(2)} {a.unite}
                          </td>
                          <td className="px-4 py-2 text-right">{a.nb_ventes}</td>
                          <td className="px-4 py-2 text-right font-semibold">{fmt(a.ca)}</td>
                          <td className={`px-4 py-2 text-right ${a.marge > 0 ? "text-green-600" : "text-red-500"}`}>
                            {fmt(a.marge)}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            )}

            {/* ---- Stock ---- */}
            {onglet === "stock" && (
              <div className="space-y-4">
                <div className="flex gap-2">
                  <Button size="sm" variant="outline" onClick={handleImprimerStock}>
                    <Printer className="h-3.5 w-3.5 mr-1.5" /> Imprimer
                  </Button>
                  <Button size="sm" variant="outline" onClick={handleExcelStock}>
                    <Download className="h-3.5 w-3.5 mr-1.5" /> Excel
                  </Button>
                </div>
                <div className="flex gap-3 text-xs">
                  <span className="text-green-600 font-medium">
                    ● OK : {stock.filter(s => s.statut === "ok").length}
                  </span>
                  <span className="text-orange-800 font-medium">
                    ● Alerte : {stock.filter(s => s.statut === "alerte").length}
                  </span>
                  <span className="text-red-600 font-medium">
                    ● Rupture : {stock.filter(s => s.statut === "rupture").length}
                  </span>
                  <span className="ml-auto font-bold">
                    Valeur totale : {fmt(stock.reduce((s, a) => s + a.valeur_stock, 0))}
                  </span>
                </div>
                {avisStockNegatif(stock) && (
                  <p className="text-xs text-orange-800">{avisStockNegatif(stock)}.</p>
                )}
                <div className="border border-border rounded-xl overflow-hidden">
                  <table className="w-full text-sm">
                    <thead className="bg-muted text-xs">
                      <tr>
                        <th className="text-left px-4 py-2.5">Article</th>
                        <th className="text-left px-3 py-2.5">Magasin</th>
                        <th className="text-right px-4 py-2.5">Quantité</th>
                        <th className="text-right px-4 py-2.5">P.A. (F)</th>
                        <th className="text-right px-4 py-2.5">Valeur (F)</th>
                        <th className="text-center px-4 py-2.5">Statut</th>
                      </tr>
                    </thead>
                    <tbody>
                      {stock.map((a, i) => (
                        <tr key={i}
                          className={`border-t border-border ${i % 2 === 1 ? "bg-muted/20" : ""} ${
                            a.statut === "rupture" ? "bg-red-50" : ""
                          }`}>
                          <td className="px-4 py-2 font-medium">{a.nom}</td>
                          <td className="px-3 py-2 text-xs text-muted-foreground">{a.depot}</td>
                          <td className="px-4 py-2 text-right">
                            {a.quantite % 1 === 0 ? a.quantite : a.quantite.toFixed(2)} {a.unite}
                          </td>
                          <td className="px-4 py-2 text-right text-muted-foreground">
                            {a.prix_achat > 0 ? fmt(a.prix_achat) : "—"}
                          </td>
                          <td className="px-4 py-2 text-right font-medium">
                            {a.valeur_stock > 0 ? fmt(a.valeur_stock) : "—"}
                          </td>
                          <td className="px-4 py-2 text-center">
                            <span className={`text-xs font-medium ${
                              a.statut === "rupture" ? "text-red-600" :
                              a.statut === "alerte"  ? "text-orange-800" :
                              "text-green-600"
                            }`}>
                              {a.statut === "rupture" ? "Rupture" :
                               a.statut === "alerte"  ? "Alerte" : "OK"}
                            </span>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            )}

            {/* ---- Créances par ancienneté ---- */}
            {onglet === "creances" && creances && (
              <div className="space-y-4">
                <div className="flex gap-2">
                  <Button size="sm" variant="outline" onClick={async () => {
                    await imprimerRapport(genererRapportCreancesHTML(creances), "rapport_creances");
                  }}>
                    <Printer className="h-3.5 w-3.5 mr-1.5" /> Imprimer
                  </Button>
                  <Button size="sm" variant="outline" onClick={async () => {
                    await exporterExcel([{ nom: "Créances", donnees: [
                      { "Tranche": "< 30j",  "Nb": creances.moins_30j.nb,     "Montant (F)": creances.moins_30j.montant },
                      { "Tranche": "30-60j", "Nb": creances.tranche_30_60.nb, "Montant (F)": creances.tranche_30_60.montant },
                      { "Tranche": "60-90j", "Nb": creances.tranche_60_90.nb, "Montant (F)": creances.tranche_60_90.montant },
                      { "Tranche": "> 90j",  "Nb": creances.plus_90j.nb,      "Montant (F)": creances.plus_90j.montant },
                    ]}], "rapport_creances.xlsx");
                  }}>
                    <Download className="h-3.5 w-3.5 mr-1.5" /> Excel
                  </Button>
                </div>

                {[
                  { label: "Moins de 30 jours",  data: creances.moins_30j,     couleur: "bg-gray-50 border-gray-200" },
                  { label: "30 à 60 jours",      data: creances.tranche_30_60, couleur: "bg-card border-border border-l-4 border-l-amber-600" },
                  { label: "60 à 90 jours",      data: creances.tranche_60_90, couleur: "bg-card border-border border-l-4 border-l-orange-600" },
                  { label: "Plus de 90 jours",   data: creances.plus_90j,      couleur: "bg-red-50 border-red-200" },
                ].map(t => (
                  <div key={t.label}
                    className={`border rounded-xl px-5 py-4 ${t.couleur} flex items-center justify-between`}>
                    <div>
                      <p className="text-sm font-semibold">{t.label}</p>
                      <p className="text-xs text-muted-foreground">
                        {t.data.nb} créance{t.data.nb > 1 ? "s" : ""}
                      </p>
                    </div>
                    <p className="text-xl font-bold">{fmt(t.data.montant)}</p>
                  </div>
                ))}

                <div className="border-t border-border pt-4">
                  <div className="flex justify-between text-sm font-bold">
                    <span>Total créances</span>
                    <span>{fmt(
                      creances.moins_30j.montant +
                      creances.tranche_30_60.montant +
                      creances.tranche_60_90.montant +
                      creances.plus_90j.montant
                    )}</span>
                  </div>
                </div>
              </div>
            )}
            {/* ---- TVA ---- */}
            {onglet === "journaux" && <JournauxComptables />}

            {onglet === "tva" && tva && (
              <div className="space-y-4">
                <div className="flex gap-2">
                  <Button size="sm" variant="outline" onClick={async () => {
                    await imprimerRapport(genererRapportTVAHTML(tva, avecRetoursTva, lue.debut, lue.fin), "rapport_tva");
                  }}>
                    <Printer className="h-3.5 w-3.5 mr-1.5" /> Imprimer
                  </Button>
                  <Button size="sm" variant="outline" onClick={async () => {
                    await exporterExcel([{ nom: "TVA", donnees: tva.par_taux.map(t => ({
                      "Taux": `${t.taux * 100}%`,
                      "Base HT (F)": t.total_ht,
                      ...(avecRetoursTva ? { "TVA des retours (F)": -t.tva_retours } : {}),
                      "TVA collectée (F)": t.total_tva,
                      "Nb ventes": t.nb_ventes,
                    }))}], "rapport_tva.xlsx");
                  }}>
                    <Download className="h-3.5 w-3.5 mr-1.5" /> Excel
                  </Button>
                </div>

                {tva.par_taux.length === 0 ? (
                  <p className="text-sm text-muted-foreground text-center py-8">
                    Aucune TVA collectée sur cette période
                  </p>
                ) : (
                  <>
                    <div className="border border-border rounded-xl overflow-hidden">
                      <table className="w-full text-sm">
                        <thead className="bg-muted text-xs">
                          <tr>
                            <th className="text-left px-4 py-2.5">Taux TVA</th>
                            <th className="text-right px-4 py-2.5">Base HT</th>
                            {avecRetoursTva && (
                              <th className="text-right px-4 py-2.5">TVA des retours</th>
                            )}
                            <th className="text-right px-4 py-2.5">TVA collectée</th>
                            <th className="text-right px-4 py-2.5">Nb ventes</th>
                          </tr>
                        </thead>
                        <tbody>
                          {tva.par_taux.map((t, i) => (
                            <tr key={i}
                              className={`border-t border-border ${i % 2 === 1 ? "bg-muted/20" : ""}`}>
                              <td className="px-4 py-2 font-medium">{t.taux * 100}%</td>
                              <td className="px-4 py-2 text-right">{fmt(t.total_ht)}</td>
                              {avecRetoursTva && (
                                <td className="px-4 py-2 text-right text-muted-foreground">
                                  {t.tva_retours ? `−${fmt(t.tva_retours)}` : "—"}
                                </td>
                              )}
                              <td className="px-4 py-2 text-right font-semibold text-blue-600">
                                {fmt(t.total_tva)}
                              </td>
                              <td className="px-4 py-2 text-right text-muted-foreground">
                                {t.nb_ventes}
                              </td>
                            </tr>
                          ))}
                        </tbody>
                        <tfoot className="border-t-2 border-border bg-muted/50">
                          <tr>
                            <td colSpan={avecRetoursTva ? 3 : 2} className="px-4 py-2 font-bold">
                              Total TVA collectée
                            </td>
                            <td className="px-4 py-2 text-right font-bold text-blue-700">
                              {fmt(tva.total_tva)}
                            </td>
                            <td></td>
                          </tr>
                        </tfoot>
                      </table>
                    </div>
                  </>
                )}
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
}