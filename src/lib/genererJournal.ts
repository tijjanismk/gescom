// lib/genererJournal.ts — le cahier du jour imprimé, et ce qu'il partage
// avec l'écran (types, libellés).

import { esc } from "@/lib/impression";

export interface LigneVente {
  date: string; client: string; description: string; unite: string;
  prix_unitaire: number; quantite: number;
  montant_ttc: number; montant_ht: number;
  mode: string; numero: string | null;
}
export interface HorsJour {
  client: string; montant: number; mode: string;
  date: string; date_vente: string; type: "solde" | "acompte";
}
// « paye » est l'argent reçu ; la dette éteinte par un retour est dans
// « rendu » (D53). Total − rendu − payé = reste.
export interface Impaye {
  client: string; date_vente: string;
  total: number; rendu: number; paye: number; reste: number;
}
export interface Achat {
  fournisseur: string; description: string;
  quantite: number; prix_unitaire: number; montant: number; date: string;
}
export interface Retour {
  sens: "client" | "fournisseur" | "echange"; tiers: string; description: string;
  quantite: number; prix_unitaire: number; montant: number; date: string;
}
// Mouvements sans effet monétaire : entrées manuelles, ajustements
// d'inventaire, transferts. Hors des totaux, mais la marchandise a bougé.
export interface Decouvert {
  article: string; unite_base: string; quantite: number; client: string;
}
export interface Mouvement {
  type: string; libelle: string; description: string;
  quantite: number; entrant: boolean; motif: string;
  depot: string; auteur: string; date: string;
}
export interface Depense {
  libelle: string; categorie: string; moyen: string;
  montant: number; date: string;
}
// Ce que le noyau a constaté sans pouvoir le corriger : un montant ni
// imputable ni remboursable, un lien qui ne s'est pas écrit. Avant,
// une ligne sur stderr que personne ne lisait.
export interface Anomalie {
  date: string; entite_type: string; entite_id: string; message: string;
}
export interface Journal {
  date: string;
  anomalies: Anomalie[];
  ventes: LigneVente[];
  hors_jour: HorsJour[];
  impayes: Impaye[];
  achats: Achat[];
  retours: Retour[];
  mouvements: Mouvement[];
  decouverts: Decouvert[];
  depenses: Depense[];
  depenses_par_categorie: { categorie: string; montant: number }[];
  caisse_par_moyen: { moyen: string; entrees: number; sorties: number }[];
  totaux: {
    // ca_jour : net des retours du jour (D53) ; ventes_jour : le total
    // du détail des ventes ; retours_jour : ce qui en est déduit.
    ca_jour: number; ca_jour_ht: number; encaisse_jour: number;
    ventes_jour: number; retours_jour: number;
    hors_jour: number; impayes: number; achats: number | null;
    depenses: number; reglement_fournisseur: number; nb_ventes: number;
  };
}

/** null : le serveur cache ce chiffre (prix d'achat, reste d'un client). */
export function fmt(n: number | null): string {
  if (n === null) return "—";
  return new Intl.NumberFormat("fr-ML").format(n) + " F";
}
export function fmtHeure(iso: string): string {
  return new Date(iso).toLocaleTimeString("fr-ML", {
    hour: "2-digit", minute: "2-digit",
  });
}
export function fmtDateCourt(iso: string): string {
  return new Date(iso).toLocaleDateString("fr-ML", {
    day: "2-digit", month: "2-digit",
  });
}
export function fmtQte(n: number): string {
  return n % 1 === 0 ? String(n) : n.toFixed(2);
}
export function fmtCategorie(c: string): string {
  return {
    transport: "Transport", carburant: "Carburant", loyer: "Loyer",
    salaire: "Salaire", electricite: "Électricité", eau: "Eau",
    fourniture: "Fournitures", entretien: "Entretien", taxe: "Taxe",
    autre: "Autre",
  }[c] ?? c;
}
export function fmtMoyen(m: string): string {
  return {
    especes: "Espèces", orange_money: "Orange Money",
    moov_money: "Moov Money", cheque: "Chèque", avoir: "Avoir",
  }[m] ?? m;
}

/**
 * Journal du jour en HTML imprimable.
 *
 * Reprend l'ordre de l'écran, qui est celui du cahier tenu sous Excel :
 * ventes, hors du jour, mouvements, dépenses, récapitulatif. Le patron
 * relit dans cet ordre le soir ; changer l'ordre à l'impression le
 * ferait chercher.
 */
export function genererJournalHTML(d: Journal): string {
  const f = fmt;
  const h = (iso: string) =>
    new Date(iso).toLocaleTimeString("fr-ML", {
      hour: "2-digit", minute: "2-digit",
    });
  const dc = (iso: string) =>
    new Date(iso).toLocaleDateString("fr-ML", {
      day: "2-digit", month: "2-digit",
    });
  const t = d.totaux;
  const avecRendu = (d.impayes ?? []).some(im => im.rendu > 0);

  const section = (titre: string, entetes: string[], lignes: string[]) =>
    lignes.length === 0 ? "" : `
      <h2>${titre}</h2>
      <table>
        <thead><tr>${entetes.map(e => `<th>${e}</th>`).join("")}</tr></thead>
        <tbody>${lignes.join("")}</tbody>
      </table>`;

  return `<!DOCTYPE html>
<html lang="fr"><head><meta charset="UTF-8">
<title>Journal du ${esc(d.date)}</title>
<style>
  * { margin:0; padding:0; box-sizing:border-box; }
  body { font-family:Arial,sans-serif; font-size:11px; padding:10mm; }
  h1 { font-size:17px; border-bottom:2px solid #000; padding-bottom:5px; }
  h2 { font-size:12px; margin:12px 0 4px; background:#eee;
       padding:4px 6px; }
  table { width:100%; border-collapse:collapse; }
  th { text-align:left; font-size:10px; border-bottom:1px solid #000;
       padding:3px 5px; }
  td { padding:3px 5px; border-bottom:1px solid #eee; }
  .d { text-align:right; }
  .recap td { padding:4px 6px; font-size:12px; }
  .recap .cle { color:#555; }
  .recap .val { text-align:right; font-weight:bold; }
  @media print { body { margin:0; } @page { size:A4; margin:8mm; } }
</style></head>
<body>
  <h1>Journal du ${esc(d.date)}</h1>

  ${section("Ventes du jour",
    ["Heure", "Client", "Article", "P.U.", "Qté", "Montant", "Règlement"],
    (d.ventes ?? []).map(v => `<tr>
      <td>${h(v.date)}</td><td>${esc(v.client)}</td>
      <td>${esc(v.description)}</td>
      <td class="d">${f(v.prix_unitaire)}</td>
      <td class="d">${v.quantite} ${esc(v.unite)}</td>
      <td class="d">${f(v.montant_ttc)}</td>
      <td>${v.mode === "comptant" ? "Comptant" : "Crédit"}</td></tr>`))}

  ${section("Hors du jour — encaissé sur ventes antérieures",
    ["Client", "Vente du", "Nature", "Moyen", "Montant"],
    (d.hors_jour ?? []).map(x => `<tr>
      <td>${esc(x.client)}</td><td>${dc(x.date_vente)}</td>
      <td>${x.type === "solde" ? "Solde" : "Acompte"}</td>
      <td>${esc(fmtMoyen(x.mode))}</td>
      <td class="d">${f(x.montant)}</td></tr>`))}

  ${section("Achats fournisseur (facturés)",
    ["Fournisseur", "Description", "P.U.", "Qté", "Montant"],
    (d.achats ?? []).map(a => `<tr>
      <td>${esc(a.fournisseur)}</td><td>${esc(a.description)}</td>
      <td class="d">${f(a.prix_unitaire)}</td>
      <td class="d">${a.quantite}</td>
      <td class="d">${f(a.montant)}</td></tr>`))}

  ${section("Retours marchandises",
    ["Sens", "Tiers", "Description", "Qté", "Montant"],
    (d.retours ?? []).map(r => `<tr>
      <td>${r.sens === "client" ? "Retour client"
        : r.sens === "echange" ? "Sortie échange" : "Retour fournisseur"}</td>
      <td>${esc(r.tiers)}</td><td>${esc(r.description)}</td>
      <td class="d">${r.quantite}</td>
      <td class="d">${f(r.montant)}</td></tr>`))}

  ${section("Ventes à découvert",
    ["Article", "Client", "Quantité"],
    (d.decouverts ?? []).map(x => `<tr>
      <td>${esc(x.article)}</td><td>${esc(x.client)}</td>
      <td class="d">${x.quantite} ${esc(x.unite_base)}</td></tr>`))}

  ${section("Mouvements de stock",
    ["Type", "Article", "Magasin", "Motif", "Qté"],
    (d.mouvements ?? []).map(m => `<tr>
      <td>${esc(m.libelle)}</td><td>${esc(m.description)}</td>
      <td>${esc(m.depot)}</td><td>${esc(m.motif || "—")}</td>
      <td class="d">${m.entrant ? "+" : "−"} ${m.quantite}</td></tr>`))}

  ${section("Dépenses",
    ["Heure", "Libellé", "Poste", "Moyen", "Montant"],
    (d.depenses ?? []).map(x => `<tr>
      <td>${h(x.date)}</td><td>${esc(x.libelle)}</td><td>${esc(fmtCategorie(x.categorie))}</td>
      <td>${esc(fmtMoyen(x.moyen))}</td>
      <td class="d">${f(x.montant)}</td></tr>`))}

  ${section("Situation non payée",
    ["Client", "Vente du", "Total", ...(avecRendu ? ["Rendu"] : []), "Payé", "Reste dû"],
    (d.impayes ?? []).map(im => `<tr>
      <td>${esc(im.client)}</td><td>${dc(im.date_vente)}</td>
      <td class="d">${f(im.total)}</td>
      ${avecRendu ? `<td class="d">${im.rendu > 0 ? f(im.rendu) : "—"}</td>` : ""}
      <td class="d">${f(im.paye)}</td>
      <td class="d">${f(im.reste)}</td></tr>`))}

  <h2>Récapitulatif</h2>
  <table class="recap">
    <tr><td class="cle">Chiffre d'affaires du jour</td>
        <td class="val">${f(t?.ca_jour ?? 0)}</td></tr>
    ${(t?.retours_jour ?? 0) > 0 ? `<tr><td class="cle">Dont retours du jour</td>
        <td class="val">− ${f(t?.retours_jour ?? 0)}</td></tr>` : ""}
    <tr><td class="cle">Encaissé du jour</td>
        <td class="val">${f(t?.encaisse_jour ?? 0)}</td></tr>
    <tr><td class="cle">Dont hors du jour</td>
        <td class="val">${f(t?.hors_jour ?? 0)}</td></tr>
    <tr><td class="cle">Achats marchandises</td>
        <td class="val">− ${f(t?.achats ?? null)}</td></tr>
    <tr><td class="cle">Règlements fournisseur</td>
        <td class="val">− ${f(t?.reglement_fournisseur ?? 0)}</td></tr>
    <tr><td class="cle">Dépenses</td>
        <td class="val">− ${f(t?.depenses ?? 0)}</td></tr>
    <tr><td class="cle">Impayés clients (cumul)</td>
        <td class="val">${f(t?.impayes ?? 0)}</td></tr>
  </table>

  ${(d.caisse_par_moyen ?? []).length === 0 ? "" : `
  <h2>Mouvements de caisse par moyen</h2>
  <table>
    <thead><tr><th>Moyen</th><th>Entrées</th><th>Sorties</th><th>Solde</th></tr></thead>
    <tbody>${d.caisse_par_moyen.map(c => `<tr>
      <td>${esc(fmtMoyen(c.moyen))}</td>
      <td class="d">+ ${f(c.entrees)}</td>
      <td class="d">− ${f(c.sorties)}</td>
      <td class="d">${f(c.entrees - c.sorties)}</td></tr>`).join("")}</tbody>
  </table>`}

  <p style="margin-top:8px;font-size:10px;color:#666">
    Le chiffre d'affaires et l'encaissé ne s'additionnent pas : l'un
    mesure ce qui a été vendu, l'autre l'argent reçu, y compris sur des
    ventes anciennes.
  </p>

  <div style="display:flex;justify-content:space-between;margin-top:28px">
    <div style="width:45%;border-top:1px solid #000;padding-top:5px;
                text-align:center">Le caissier</div>
    <div style="width:45%;border-top:1px solid #000;padding-top:5px;
                text-align:center">Le patron</div>
  </div>

  <script>window.onload = () => { window.focus(); window.print(); }</script>
</body></html>`;
}
