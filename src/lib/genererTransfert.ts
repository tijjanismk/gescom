// lib/genererTransfert.ts — le bon de transfert entre deux magasins.

import { esc } from "@/lib/impression";

// =====================================================================
//  Bon de transfert imprimable
// =====================================================================
//
//  Volontairement sobre : pas de montant. Un transfert ne vaut rien
//  comptablement, il déplace. Ce que le gérant signe, c'est la
//  réception de quantités.

export function genererBonTransfertHTML(d: any): string {
  const lignes = d.lignes.map((l: any, i: number) => `
    <tr style="background:${i % 2 ? "#f9f9f9" : "#fff"};border-bottom:1px solid #eee">
      <td style="padding:6px 8px">${esc(l.article)}</td>
      <td style="padding:6px 8px;text-align:center">${esc(l.unite)}</td>
      <td style="padding:6px 8px;text-align:right;font-weight:600">
        ${l.quantite % 1 === 0 ? l.quantite : l.quantite.toFixed(2)}
      </td>
      <td style="padding:6px 8px;width:90px"></td>
    </tr>`).join("");

  return `<!DOCTYPE html>
<html lang="fr"><head><meta charset="UTF-8">
<title>${esc(d.bon)}</title>
<style>
  *{margin:0;padding:0;box-sizing:border-box}
  body{font-family:Arial,sans-serif;font-size:12px;padding:14mm}
  @media print{@page{size:210mm 297mm;margin:0}}
</style></head><body>

<div style="display:flex;justify-content:space-between;margin-bottom:16px">
  <div>
    <div style="font-size:17px;font-weight:bold">${esc(d.societe.nom)}</div>
    ${d.societe.adresse ? `<div style="font-size:10px;color:#555">${esc(d.societe.adresse)}</div>` : ""}
    ${d.societe.telephone ? `<div style="font-size:10px;color:#555">Tél : ${esc(d.societe.telephone)}</div>` : ""}
  </div>
  <div style="text-align:right">
    <div style="font-size:15px;font-weight:bold">BON DE TRANSFERT</div>
    <div style="margin-top:4px">N° <strong>${esc(d.bon)}</strong></div>
    <div style="font-size:10px;color:#555">
      Date : ${new Date(d.date).toLocaleDateString("fr-ML")} à
      ${new Date(d.date).toLocaleTimeString("fr-ML", {
        hour: "2-digit", minute: "2-digit" })}
    </div>
  </div>
</div>

<table style="width:100%;margin-bottom:14px;border:1px solid #ddd">
  <tr>
    <td style="padding:8px;border-right:1px solid #ddd;width:50%">
      <div style="font-size:9px;color:#777;text-transform:uppercase">Départ</div>
      <div style="font-weight:bold">${esc(d.depot_source)}</div>
    </td>
    <td style="padding:8px">
      <div style="font-size:9px;color:#777;text-transform:uppercase">Destination</div>
      <div style="font-weight:bold">${esc(d.depot_dest)}</div>
    </td>
  </tr>
</table>

${d.motif ? `<div style="margin-bottom:10px;font-size:11px;color:#555">
  <em>Motif : ${esc(d.motif)}</em></div>` : ""}

<table style="width:100%;border-collapse:collapse;margin-bottom:20px">
  <thead>
    <tr style="background:#f0f0f0;border-bottom:2px solid #000">
      <th style="text-align:left;padding:6px 8px">Désignation</th>
      <th style="text-align:center;padding:6px 8px">Unité</th>
      <th style="text-align:right;padding:6px 8px">Quantité</th>
      <th style="text-align:center;padding:6px 8px">Reçu</th>
    </tr>
  </thead>
  <tbody>${lignes}</tbody>
</table>

<div style="font-size:10px;color:#777;margin-bottom:24px">
  Ce bon ne constitue ni une vente ni un achat. Aucun montant n'est dû.
</div>

<div style="display:flex;justify-content:space-between;margin-top:40px">
  <div style="width:45%;border-top:1px solid #000;padding-top:6px;text-align:center">
    Remis par — ${esc(d.auteur)}
  </div>
  <div style="width:45%;border-top:1px solid #000;padding-top:6px;text-align:center">
    Reçu par
  </div>
</div>

<script>window.onload = () => { window.focus(); window.print(); }</script>
</body></html>`;
}
