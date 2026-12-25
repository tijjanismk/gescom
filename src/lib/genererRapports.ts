// lib/genererRapports.ts — les rapports imprimés, et ce qu'ils partagent
// avec l'écran (types, libellés).

import { esc } from "@/lib/impression";

// =====================================================================
//  Types
// =====================================================================

// `salaires` / `apres_salaires` : le coût de la paie du mois (Gescom
// Équipe), null pour qui ne lit pas la paie.
// `ca` est NET des retours du mois ; `encaisse` ne compte pas la dette
// éteinte par un retour ; `creances` est ce qui reste dû sur les ventes
// du mois — `ca - encaisse` ne le dit plus dès qu'un retour a eu lieu.
export interface MoisCA {
  mois: string; ca: number; nb_ventes: number; encaisse: number;
  retours?: number; creances?: number;
  salaires?: number | null; apres_salaires?: number | null;
}
export interface ClientRapport {
  id: string; code: string; nom: string; telephone?: string;
  ca: number; nb_ventes: number; creances: number;
}
export interface ArticleRapport {
  id: string; nom: string; unite: string;
  ca: number; qte_vendue: number; nb_ventes: number; marge: number;
}
export interface StockRapport {
  nom: string; unite: string; quantite: number;
  prix_achat: number; valeur_stock: number; depot: string; statut: string;
  /** Stock sous zéro : il vaut 0 F, et se signale (I7). */
  en_negatif?: boolean;
}
// D53 : base HT et TVA nettes des retours datés dans la période ;
// `tva_retours` dit ce qui en a été déduit (sans TVA, jamais de HT).
export interface TVARapport {
  par_taux: {
    taux: number; total_tva: number; total_ht: number; nb_ventes: number;
    tva_retours: number; nb_retours: number;
  }[];
  total_tva: number;
  tva_retours: number;
}

export interface CreanceRapport {
  moins_30j: { montant: number; nb: number };
  tranche_30_60: { montant: number; nb: number };
  tranche_60_90: { montant: number; nb: number };
  plus_90j: { montant: number; nb: number };
}

// =====================================================================
//  Utilitaires
// =====================================================================

export function fmt(n: number) {
  return new Intl.NumberFormat("fr-ML").format(n) + " F";
}
/** Le reste dû des ventes du mois, tel que le serveur le calcule (D41). */
export function creancesDuMois(m: MoisCA): number {
  return m.creances ?? Math.max(0, m.ca - m.encaisse);
}
export function nomMois(ym: string) {
  const [y, m] = ym.split("-");
  return new Date(parseInt(y), parseInt(m) - 1).toLocaleDateString("fr-ML", {
    month: "long", year: "numeric"
  });
}

/** « 3 articles en stock négatif, comptés pour 0 F », ou rien. */
export function avisStockNegatif(stock: StockRapport[]): string {
  const n = stock.filter(a => a.en_negatif).length;
  if (n === 0) return "";
  return n === 1
    ? "1 article en stock négatif, compté pour 0 F"
    : `${n} articles en stock négatif, comptés pour 0 F`;
}

// Période par défaut : début du mois → aujourd'hui

function genererHTMLRapport(titre: string, tableauHTML: string, periode?: string): string {
  return `<!DOCTYPE html>
<html lang="fr">
<head>
  <meta charset="UTF-8">
  <title>${esc(titre)}</title>
  <style>
    * { margin:0; padding:0; box-sizing:border-box; }
    body { font-family:Arial,sans-serif; font-size:12px; color:#000; padding:15mm; }
    h1 { font-size:18px; margin-bottom:4px; }
    .periode { font-size:11px; color:#555; margin-bottom:16px; }
    table { width:100%; border-collapse:collapse; }
    th { background:#f0f0f0; padding:6px 8px; text-align:left; font-size:11px; border-bottom:2px solid #000; }
    td { padding:5px 8px; border-bottom:1px solid #eee; font-size:11px; }
    tr:nth-child(even) { background:#fafafa; }
    .droite { text-align:right; }
    .total { font-weight:bold; border-top:2px solid #000; }
    @media print { @page { size:A4; margin:10mm; } }
  </style>
</head>
<body>
  <h1>${esc(titre)}</h1>
  ${periode ? `<div class="periode">${esc(periode)}</div>` : ""}
  ${tableauHTML}
  <div style="margin-top:16px;font-size:10px;color:#aaa;border-top:1px solid #ddd;padding-top:8px;">
    Généré le ${new Date().toLocaleDateString("fr-ML", { day:"2-digit", month:"2-digit", year:"numeric", hour:"2-digit", minute:"2-digit" })}
  </div>
  <script>window.onload = () => { window.focus(); window.print(); }</script>
</body>
</html>`;
}

export function genererRapportCAHTML(moisCA: MoisCA[], voitSalaires: boolean): string {
  const lignes = moisCA.map(m => `
    <tr>
      <td>${esc(nomMois(m.mois))}</td>
      <td class="droite">${m.nb_ventes}</td>
      <td class="droite">${fmt(m.ca)}</td>
      <td class="droite">${fmt(m.encaisse)}</td>
      <td class="droite">${fmt(creancesDuMois(m))}</td>
      ${voitSalaires ? `<td class="droite">${fmt(m.salaires ?? 0)}</td><td class="droite">${fmt(m.apres_salaires ?? 0)}</td>` : ""}
    </tr>`).join("");
  const totalCA = moisCA.reduce((s, m) => s + m.ca, 0);
  const totalEnc = moisCA.reduce((s, m) => s + m.encaisse, 0);
  const totalCre = moisCA.reduce((s, m) => s + creancesDuMois(m), 0);
  const totalSal = moisCA.reduce((s, m) => s + (m.salaires ?? 0), 0);
  return genererHTMLRapport("Rapport CA mensuel", `
    <table>
      <thead><tr>
        <th>Mois</th><th class="droite">Ventes</th>
        <th class="droite">CA (F)</th><th class="droite">Encaissé (F)</th>
        <th class="droite">Créances (F)</th>
        ${voitSalaires ? `<th class="droite">Salaires (F)</th><th class="droite">Après salaires (F)</th>` : ""}
      </tr></thead>
      <tbody>${lignes}</tbody>
      <tfoot><tr class="total">
        <td>TOTAL</td><td></td>
        <td class="droite">${fmt(totalCA)}</td>
        <td class="droite">${fmt(totalEnc)}</td>
        <td class="droite">${fmt(totalCre)}</td>
        ${voitSalaires ? `<td class="droite">${fmt(totalSal)}</td><td class="droite">${fmt(totalCA - totalSal)}</td>` : ""}
      </tr></tfoot>
    </table>`);
}

export function genererRapportClientsHTML(topClients: ClientRapport[], dateDebut: string, dateFin: string): string {
  const lignes = topClients.map((c, i) => `
    <tr>
      <td>${i+1}</td><td>${esc(c.nom)}</td><td>${esc(c.code)}</td>
      <td>${esc(c.telephone ?? "—")}</td>
      <td class="droite">${c.nb_ventes}</td>
      <td class="droite">${fmt(c.ca)}</td>
      <td class="droite" style="color:${c.creances > 0 ? "#e65c00" : "inherit"}">
        ${c.creances > 0 ? fmt(c.creances) : "—"}
      </td>
    </tr>`).join("");
  const periode = `Du ${dateDebut} au ${dateFin}`;
  return genererHTMLRapport("Top clients", `
    <table>
      <thead><tr>
        <th>#</th><th>Client</th><th>Code</th><th>Téléphone</th>
        <th class="droite">Ventes</th><th class="droite">CA (F)</th>
        <th class="droite">Créances (F)</th>
      </tr></thead>
      <tbody>${lignes}</tbody>
    </table>`, periode);
}

export function genererRapportArticlesHTML(topArticles: ArticleRapport[], dateDebut: string, dateFin: string): string {
  const lignes = topArticles.map((a, i) => `
    <tr>
      <td>${i+1}</td><td>${esc(a.nom)}</td>
      <td class="droite">${a.qte_vendue % 1 === 0 ? a.qte_vendue : a.qte_vendue.toFixed(2)} ${esc(a.unite)}</td>
      <td class="droite">${a.nb_ventes}</td>
      <td class="droite">${fmt(a.ca)}</td>
      <td class="droite">${fmt(a.marge)}</td>
    </tr>`).join("");
  return genererHTMLRapport("Top articles", `
    <table>
      <thead><tr>
        <th>#</th><th>Article</th><th class="droite">Qté vendue</th>
        <th class="droite">Ventes</th><th class="droite">CA (F)</th>
        <th class="droite">Marge (F)</th>
      </tr></thead>
      <tbody>${lignes}</tbody>
    </table>`, `Du ${dateDebut} au ${dateFin}`);
}

export function genererRapportStockHTML(stock: StockRapport[]): string {
  const valeurTotale = stock.reduce((s, a) => s + a.valeur_stock, 0);
  const avis = avisStockNegatif(stock);
  const lignes = stock.map(a => `
    <tr>
      <td>${esc(a.nom)}</td><td>${esc(a.depot)}</td>
      <td class="droite">${a.quantite % 1 === 0 ? a.quantite : a.quantite.toFixed(2)} ${esc(a.unite)}</td>
      <td class="droite">${fmt(a.prix_achat)}</td>
      <td class="droite">${fmt(a.valeur_stock)}</td>
      <td style="color:${a.statut==="rupture"?"#dc2626":a.statut==="alerte"?"#e65c00":"#16a34a"}">
        ${a.statut === "rupture" ? "Rupture" : a.statut === "alerte" ? "Alerte" : "OK"}
      </td>
    </tr>`).join("");
  return genererHTMLRapport("État du stock", `
    <table>
      <thead><tr>
        <th>Article</th><th>Magasin</th><th class="droite">Qté</th>
        <th class="droite">P.A. (F)</th><th class="droite">Valeur (F)</th>
        <th>Statut</th>
      </tr></thead>
      <tbody>${lignes}</tbody>
      <tfoot><tr class="total">
        <td colspan="4">VALEUR TOTALE STOCK</td>
        <td class="droite">${fmt(valeurTotale)}</td><td></td>
      </tr></tfoot>
    </table>
    ${avis ? `<p style="margin-top:8px">${avis}.</p>` : ""}`);
}

export function genererRapportCreancesHTML(creances: CreanceRapport): string {
  const tranches = [
    { label: "Moins de 30 jours",   data: creances.moins_30j    },
    { label: "30 à 60 jours",       data: creances.tranche_30_60 },
    { label: "60 à 90 jours",       data: creances.tranche_60_90 },
    { label: "Plus de 90 jours",    data: creances.plus_90j     },
  ];
  const lignes = tranches.map(t =>
    `<tr><td>${t.label}</td><td class="droite">${t.data.nb}</td>
     <td class="droite">${fmt(t.data.montant)}</td></tr>`
  ).join("");
  return genererHTMLRapport("Créances par ancienneté", `
    <table>
      <thead><tr>
        <th>Tranche</th>
        <th class="droite">Nb créances</th>
        <th class="droite">Montant (F)</th>
      </tr></thead>
      <tbody>${lignes}</tbody>
    </table>`);
}

export function genererRapportTVAHTML(tva: TVARapport, avecRetoursTva: boolean, dateDebut: string, dateFin: string): string {
  const lignes = tva.par_taux.map(t =>
    `<tr><td>${t.taux * 100}%</td>
     <td class="droite">${fmt(t.total_ht)}</td>
     ${avecRetoursTva ? `<td class="droite">${t.tva_retours ? "−" + fmt(t.tva_retours) : "—"}</td>` : ""}
     <td class="droite">${fmt(t.total_tva)}</td>
     <td class="droite">${t.nb_ventes}</td></tr>`
  ).join("");
  return genererHTMLRapport("Rapport TVA", `
    <table>
      <thead><tr>
        <th>Taux</th>
        <th class="droite">Base HT (F)</th>
        ${avecRetoursTva ? `<th class="droite">TVA des retours (F)</th>` : ""}
        <th class="droite">TVA (F)</th>
        <th class="droite">Ventes</th>
      </tr></thead>
      <tbody>${lignes}</tbody>
      <tfoot><tr class="total">
        <td colspan="${avecRetoursTva ? 3 : 2}">TOTAL TVA COLLECTÉE</td>
        <td class="droite">${fmt(tva.total_tva)}</td>
        <td></td>
      </tr></tfoot>
    </table>
    ${avecRetoursTva ? `<p>TVA nette des articles rendus pendant la période,
      déduite à la date du retour.</p>` : ""}`, `Du ${dateDebut} au ${dateFin}`);
}
