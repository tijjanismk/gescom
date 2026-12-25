// lib/genererEtiquettes.ts — les étiquettes de code-barres.

import { svgEan13 } from "@/lib/ean13";
import { esc } from "@/lib/impression";

export interface ArticleEtiquette { nom: string; code_barre: string; prix: number }

// =====================================================================
//  Étiquettes imprimables
// =====================================================================
//
//  Le code-barres est un SVG EAN-13 (lib/ean13.ts) : 95 modules de
//  largeur identique, 31 mm, lisible à la douchette sur une imprimante
//  de bureau. Le numéro reste en clair sous les barres. Un code qui
//  n'a pas la forme EAN-13 (code fabricant exotique) garde l'ancien
//  affichage : le numéro seul.

export function genererEtiquettesHTML(articles: ArticleEtiquette[]): string {
  const cases = articles.map(a => {
    const svg = svgEan13(a.code_barre);
    return `
    <div class="etq">
      <div class="nom">${esc(a.nom)}</div>
      <div class="prix">${new Intl.NumberFormat("fr-ML").format(a.prix)} F</div>
      ${svg ? `<div class="barres">${svg}</div>` : `<div class="code">${esc(a.code_barre)}</div>`}
    </div>`;
  }).join("");

  return `<!DOCTYPE html>
<html lang="fr"><head><meta charset="UTF-8"><title>Étiquettes</title>
<style>
  *{margin:0;padding:0;box-sizing:border-box}
  body{font-family:Arial,sans-serif;padding:8mm;
       display:grid;grid-template-columns:repeat(4,1fr);gap:3mm}
  .etq{border:1px dashed #bbb;padding:2.5mm;text-align:center;
       height:34mm;display:flex;flex-direction:column;justify-content:space-between}
  .barres svg{display:block;margin:0 auto}
  .nom{font-size:9px;font-weight:600;line-height:1.15;
       overflow:hidden;max-height:22px}
  .prix{font-size:14px;font-weight:bold}
  .code{font-family:"Courier New",monospace;font-size:11px;
        letter-spacing:1px;border-top:1px solid #ddd;padding-top:1mm}
  @media print{@page{size:A4;margin:6mm} .etq{border-color:#eee}}
</style></head><body>${cases}
<script>window.onload = () => { window.focus(); window.print(); }</script>
</body></html>`;
}
