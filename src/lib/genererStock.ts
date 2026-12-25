// lib/genererStock.ts — les papiers du stock : l'état à compter, les mouvements.

import { esc } from "@/lib/impression";

export interface MouvementStock {
  date: string; type: string; libelle: string;
  article: string; unite_base: string; quantite: number; entrant: boolean;
  depot: string; motif: string; auteur: string;
  fournisseur: string; prix_achat: number | null; numero_facture: string;
}

// =====================================================================
//  État du stock imprimable
// =====================================================================
//
//  Document d'inventaire : une colonne « Compté » vide, à remplir à la
//  main dans les rayons. C'est le seul usage réel de cette impression —
//  on ne consulte pas un stock sur papier, on le vérifie.

export function genererEtatStockHTML(d: any): string {
  const fmt = (n: number) =>
    new Intl.NumberFormat("fr-ML").format(n) + " F";
  const fmtQ = (n: number) => (n % 1 === 0 ? String(n) : n.toFixed(2));
  // Sans `achats:lire_prix`, le serveur rend la valeur à null (v3, C-1) :
  // la colonne disparaît plutôt que d'imprimer des zéros qui mentent.
  const avecValeur = d.valeur_totale !== null && d.valeur_totale !== undefined;
  const nbCol = avecValeur ? 6 : 5;

  let categorieCourante = "";
  const lignes = d.lignes.map((l: any) => {
    let entete = "";
    if (l.categorie !== categorieCourante) {
      categorieCourante = l.categorie;
      entete = `<tr><td colspan="${nbCol}" style="background:#eee;padding:5px 8px;
        font-weight:bold;font-size:11px">${esc(l.categorie)}</td></tr>`;
    }
    return entete + `
      <tr style="border-bottom:1px solid #eee">
        <td style="padding:5px 8px">${esc(l.article)}</td>
        <td style="padding:5px 8px;font-size:10px;color:#666">${esc(l.depot)}</td>
        <td style="padding:5px 8px;text-align:right">${fmtQ(l.quantite)}</td>
        <td style="padding:5px 8px;font-size:10px;color:#666">${esc(l.unite)}</td>
        ${avecValeur ? `<td style="padding:5px 8px;text-align:right">${fmt(l.valeur)}</td>` : ""}
        <td style="padding:5px 8px;width:70px;border-left:1px solid #ccc"></td>
      </tr>`;
  }).join("");

  const maintenant = new Date();
  return `<!DOCTYPE html>
<html lang="fr"><head><meta charset="UTF-8"><title>État du stock</title>
<style>
  *{margin:0;padding:0;box-sizing:border-box}
  body{font-family:Arial,sans-serif;font-size:12px;padding:12mm}
  table{width:100%;border-collapse:collapse}
  @media print{@page{size:A4;margin:8mm}}
</style></head><body>

<div style="display:flex;justify-content:space-between;margin-bottom:14px">
  <div>
    <div style="font-size:16px;font-weight:bold">${esc(d.societe.nom)}</div>
    ${d.societe.adresse ? `<div style="font-size:10px;color:#555">${esc(d.societe.adresse)}</div>` : ""}
  </div>
  <div style="text-align:right">
    <div style="font-size:15px;font-weight:bold">ÉTAT DU STOCK</div>
    <div style="font-size:10px;color:#555">
      ${maintenant.toLocaleDateString("fr-ML")} à
      ${maintenant.toLocaleTimeString("fr-ML", { hour: "2-digit", minute: "2-digit" })}
    </div>
    <div style="font-size:10px;color:#555">${d.nb_articles} référence(s)</div>
  </div>
</div>

<table>
  <thead>
    <tr style="background:#f0f0f0;border-bottom:2px solid #000">
      <th style="text-align:left;padding:6px 8px">Article</th>
      <th style="text-align:left;padding:6px 8px">Magasin</th>
      <th style="text-align:right;padding:6px 8px">Théorique</th>
      <th style="text-align:left;padding:6px 8px">Unité</th>
      ${avecValeur ? `<th style="text-align:right;padding:6px 8px">Valeur</th>` : ""}
      <th style="text-align:center;padding:6px 8px;border-left:1px solid #ccc">Compté</th>
    </tr>
  </thead>
  <tbody>${lignes}</tbody>
  ${avecValeur ? `<tfoot>
    <tr style="border-top:2px solid #000;background:#f5f5f5">
      <td colspan="4" style="padding:7px 8px;font-weight:bold">
        VALEUR TOTALE DU STOCK
      </td>
      <td style="padding:7px 8px;text-align:right;font-weight:bold">
        ${fmt(d.valeur_totale)}
      </td>
      <td style="border-left:1px solid #ccc"></td>
    </tr>
  </tfoot>` : ""}
</table>

<div style="font-size:10px;color:#777;margin-top:12px">
  ${avecValeur ? "Valeur calculée au dernier prix d'achat connu. " : ""}${d.nb_negatifs > 0 ? `${d.nb_negatifs} article(s) en stock négatif, comptés 0 F : saisir l'entrée manquante. ` : ""}La colonne « Compté »
  est à remplir lors de l'inventaire, puis à saisir dans l'application.
</div>

<div style="display:flex;justify-content:space-between;margin-top:36px">
  <div style="width:45%;border-top:1px solid #000;padding-top:6px;text-align:center">
    Compté par
  </div>
  <div style="width:45%;border-top:1px solid #000;padding-top:6px;text-align:center">
    Vérifié par
  </div>
</div>

<script>window.onload = () => { window.focus(); window.print(); }</script>
</body></html>`;
}

/**
 * Historique des mouvements, imprimable.
 *
 * Sert à justifier un écart : le patron sort la liste, la compare aux
 * bons de livraison ou aux bons de sortie, et retrouve d'où vient la
 * différence. C'est le document qu'on emporte au magasin, pas celui
 * qu'on lit à l'écran — d'où le format A4 dense et les signatures.
 *
 * Aucun montant : les mouvements de stock ne sont pas des mouvements
 * d'argent, et mélanger les deux fait chercher au mauvais endroit.
 */
export function genererMouvementsHTML(
  lignes: MouvementStock[],
  filtre: { type: string; recherche: string; debut?: string; fin?: string; groupe?: boolean },
): string {
  const fmtQ = (n: number) => (n % 1 === 0 ? String(n) : n.toFixed(2));
  const fmtD = (iso: string) =>
    new Date(iso).toLocaleString("fr-ML", {
      day: "2-digit", month: "2-digit", year: "2-digit",
      hour: "2-digit", minute: "2-digit",
    });

  // Groupees : un sous-titre par article, avec le solde net, comme
  // les categories de l'etat du stock. L'ordre redevient celui de la
  // premiere apparition (la liste source est deja triee par date).
  const parArticle = new Map<string, MouvementStock[]>();
  for (const m of lignes) {
    const liste = parArticle.get(m.article);
    if (liste) liste.push(m); else parArticle.set(m.article, [m]);
  }
  const source = filtre.groupe ? Array.from(parArticle.values()).flat() : lignes;
  let articleCourant = "";
  const corps = source.map(m => {
    let entete = "";
    if (filtre.groupe && m.article !== articleCourant) {
      articleCourant = m.article;
      const groupe = parArticle.get(m.article)!;
      const net = groupe.reduce((s, x) => s + (x.entrant ? x.quantite : -x.quantite), 0);
      entete = `<tr><td colspan="8" style="background:#eee;padding:5px 6px;
        font-weight:bold;font-size:11px">
        ${esc(m.article)} — ${groupe.length} mouvement(s) · net
        ${net >= 0 ? "+" : ""}${fmtQ(net)} ${esc(m.unite_base)}
      </td></tr>`;
    }
    return entete + `
    <tr style="border-bottom:1px solid #eee">
      <td style="padding:4px 6px;font-size:10px;white-space:nowrap">${fmtD(m.date)}</td>
      <td style="padding:4px 6px;font-size:10px">${esc(m.libelle)}</td>
      <td style="padding:4px 6px;font-weight:600">${esc(m.article)}</td>
      <td style="padding:4px 6px;font-size:10px">${esc(m.depot)}</td>
      <td style="padding:4px 6px;font-size:10px;color:#666">
        ${esc(m.motif || m.fournisseur)}
      </td>
      <td style="padding:4px 6px;font-size:10px;font-family:monospace">
        ${esc(m.numero_facture || "—")}
      </td>
      <td style="padding:4px 6px;font-size:10px">${esc(m.auteur)}</td>
      <td style="padding:4px 6px;text-align:right;font-weight:bold">
        ${m.entrant ? "+" : "−"} ${fmtQ(m.quantite)} ${esc(m.unite_base)}
      </td>
    </tr>`;
  }).join("");

  const entrees = lignes.filter(m => m.entrant).length;
  const criteres = [
    filtre.type !== "tous" ? `type : ${filtre.type}` : null,
    filtre.recherche ? `article : « ${filtre.recherche} »` : null,
    // La période sur le papier : c'est elle qui rend la liste
    // opposable quand on justifie un écart d'inventaire.
    filtre.debut || filtre.fin
      ? `période : ${filtre.debut || "origine"} → ${filtre.fin || "aujourd'hui"}`
      : null,
  ].filter(Boolean).join(" · ");

  return `<!DOCTYPE html>
<html lang="fr"><head><meta charset="UTF-8">
<title>Mouvements de stock</title>
<style>
  * { margin:0; padding:0; box-sizing:border-box; }
  body { font-family:Arial,sans-serif; font-size:11px; padding:12mm; }
  table { width:100%; border-collapse:collapse; }
  th { background:#eee; border-bottom:2px solid #000; padding:5px 6px;
       text-align:left; font-size:10px; }
  @media print { body { margin:0; } @page { size:A4; margin:8mm; } }
</style></head>
<body>
  <div style="border-bottom:2px solid #000;padding-bottom:6px;margin-bottom:10px">
    <div style="font-size:16px;font-weight:bold">MOUVEMENTS DE STOCK</div>
    <div style="font-size:10px;color:#555">
      ${lignes.length} mouvement(s) · ${entrees} entrée(s),
      ${lignes.length - entrees} sortie(s)
      ${criteres ? " · " + esc(criteres) : ""}
      · édité le ${new Date().toLocaleString("fr-ML")}
    </div>
  </div>

  <table>
    <thead><tr>
      <th>Date</th><th>Type</th><th>Article</th><th>Magasin</th>
      <th>Motif</th><th>Facture</th><th>Auteur</th><th style="text-align:right">Quantité</th>
    </tr></thead>
    <tbody>${corps}</tbody>
  </table>

  <div style="margin-top:10px;font-size:10px;color:#666;
              border-top:1px solid #ddd;padding-top:6px">
    Quantités exprimées dans l'unité de base de chaque article.
    Ce document ne porte aucun montant.
  </div>

  <div style="display:flex;justify-content:space-between;margin-top:30px">
    <div style="width:45%;border-top:1px solid #000;padding-top:6px;
                text-align:center">Établi par</div>
    <div style="width:45%;border-top:1px solid #000;padding-top:6px;
                text-align:center">Vérifié par</div>
  </div>

  <script>window.onload = () => { window.focus(); window.print(); }</script>
</body></html>`;
}
