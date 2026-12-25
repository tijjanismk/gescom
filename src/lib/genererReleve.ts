// lib/genererReleve.ts — État de créance (client) / de dette (fournisseur)
//
// Un seul générateur pour les deux côtés : le document est le même, seul
// le sens change. Chez le client il réclame, chez le fournisseur il
// oppose — mais les colonnes, les totaux et les signatures sont
// identiques. En écrire deux les aurait fait diverger.
//
// Le vocabulaire, lui, ne peut pas être commun : « reste dû » veut dire
// « ce que vous me devez » d'un côté et « ce que je vous dois » de
// l'autre. C'est la seule chose que porte `cote`.

import {
  type Habillage, blocSociete, blocSignatures, mention, documentHTML,
} from "@/lib/impression";
import { libellePourCote } from "@/lib/genererRecu";

export interface LigneReleve {
  date: string;
  numero: string;
  /** Fournisseur seulement : « Facture » ou « Avoir ». */
  type?: string;
  total: number;
  /**
   * Client seulement : la dette éteinte par un retour (D53). « paye » est
   * alors l'argent reçu, et total − rendu − payé = reste.
   */
  rendu?: number;
  paye: number;
  reste: number;
}

export interface DonneesReleve {
  tiers: {
    nom: string; code?: string;
    telephone?: string | null; adresse?: string | null;
  };
  lignes: LigneReleve[];
  total_du: number;
  avoirs: number;
  net_du: number;
  societe: {
    nom: string; adresse?: string | null; telephone?: string | null;
  };
}

const MOTS = {
  client: {
    titre: "ÉTAT DE CRÉANCE",
    tiers: "Client",
    total: "TOTAL DÛ PAR LE CLIENT",
    mention:
      "Document récapitulatif des factures non soldées à ce jour. "
      + "Les règlements postérieurs à la date d'édition n'y figurent pas.",
    gauche: "Le client",
    droite: "Pour l'entreprise",
  },
  fournisseur: {
    titre: "ÉTAT DE DETTE",
    tiers: "Fournisseur",
    total: "TOTAL DÛ AU FOURNISSEUR",
    mention:
      "Document récapitulatif des factures fournisseur non soldées à ce "
      + "jour. Les règlements postérieurs à la date d'édition n'y figurent pas.",
    gauche: "Le fournisseur",
    droite: "Pour l'entreprise",
  },
} as const;

/** Vocabulaire de l'historique des versements, par côté.
 *
 *  Le document est le même des deux côtés — mêmes colonnes, mêmes règles
 *  d'affichage des annulations — mais un fournisseur à qui l'on tend une
 *  feuille titrée « encaissé par » aurait raison de la trouver fausse :
 *  c'est lui qui a reçu l'argent. */
const MOTS_HISTO = {
  client: {
    titre:   "HISTORIQUE DES RÈGLEMENTS",
    onglet:  "Règlements",
    tiers:   "Client",
    par:     "Encaissé par",
    reste:   "Reste dû après",
    total:   "TOTAL DES RÈGLEMENTS AFFICHÉS (HORS RETOURS)",
    solde:   "RESTE DÛ AUJOURD'HUI, TOUTES FACTURES",
    dette:   "la dette totale du client",
    vide:    "Aucun règlement sur cette période.",
    gauche:  "Le client",
  },
  fournisseur: {
    titre:   "HISTORIQUE DES PAIEMENTS",
    onglet:  "Paiements",
    tiers:   "Fournisseur",
    par:     "Versé par",
    reste:   "Reste à payer après",
    total:   "TOTAL DES PAIEMENTS AFFICHÉS",
    solde:   "RESTE À PAYER AUJOURD'HUI, TOUTES FACTURES",
    dette:   "ce qu'on doit encore à ce fournisseur",
    vide:    "Aucun paiement sur cette période.",
    gauche:  "Le fournisseur",
  },
} as const;

export interface LigneReleveGlobal {
  nom: string;
  code: string;
  telephone?: string | null;
  /** Nombre de factures ouvertes. */
  nb: number;
  total_du: number;
}

export interface DonneesReleveGlobal {
  lignes: LigneReleveGlobal[];
  total_general: number;
  societe: {
    nom: string; adresse?: string | null; telephone?: string | null;
  };
}

function fmt(n: number): string {
  return new Intl.NumberFormat("fr-ML").format(n) + " FCFA";
}

function fmtDate(iso: string): string {
  return new Date(iso).toLocaleDateString("fr-ML", {
    day: "2-digit", month: "2-digit", year: "numeric",
  });
}

/** Échappe le HTML : un nom de tiers est une saisie libre. */
/**
 * Les signatures d'un relevé : celles réglées pour le genre « relevé »
 * (Paramètres → Documents), tournées vers le côté fournisseur au
 * besoin ; sans réglage, celles du générateur historique.
 */
function signaturesReleve(h: Habillage, usine: string[], cote: "client" | "fournisseur"): string {
  if (!h.reglage) {
    return blocSignatures(usine.map(libelle => ({ libelle })));
  }
  return blocSignatures(h.reglage.signatures.map(s => ({ ...s, libelle: libellePourCote(s.libelle, cote) })));
}

function esc(s: string): string {
  return s.replace(/[&<>"']/g, c => (
    { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]!
  ));
}

/**
 * État GLOBAL — un tiers par ligne, tous confondus.
 *
 * C'est le document de pilotage : combien le commerce a dehors, et chez
 * qui. Il partage la feuille de style du relevé individuel, mais pas sa
 * structure — ici une ligne est un tiers, pas une facture.
 *
 * Trié du plus gros au plus petit : c'est le premier de la liste qu'on
 * appelle le lundi matin.
 */
export function genererReleveGlobalHTML(
  d: DonneesReleveGlobal,
  cote: "client" | "fournisseur",
  h: Habillage = {},
): string {
  const enteteBase64 = h.entete;
  const maintenant = new Date();
  const titre = cote === "client"
    ? "ÉTAT GLOBAL DES CRÉANCES" : "ÉTAT GLOBAL DES DETTES";
  const colTiers = cote === "client" ? "Client" : "Fournisseur";
  const totalLabel = cote === "client"
    ? "TOTAL DÛ PAR LES CLIENTS" : "TOTAL DÛ AUX FOURNISSEURS";

  const lignes = d.lignes.map((l, i) => `
    <tr>
      <td class="rang">${i + 1}</td>
      <td>
        <strong>${esc(l.nom)}</strong>
        ${l.code ? `<span class="det"> · ${esc(l.code)}</span>` : ""}
        ${l.telephone ? `<div class="det">${esc(l.telephone)}</div>` : ""}
      </td>
      <td class="d">${l.nb}</td>
      <td class="d fort">${fmt(l.total_du)}</td>
    </tr>`).join("");

  // Avec un en-tête image, l'image remplace le nom et les coordonnées,
  // pas le titre (trouvé par le banc d'écran, 23/09).
  const entete = `<div class="entete">
         <div>
           ${enteteBase64 ? "" : `${blocSociete(d.societe as Record<string, unknown>, h, 16)}`}
         </div>
         <div style="text-align:right">
           <div class="titre">${titre}</div>
           <div class="det">Édité le ${maintenant.toLocaleDateString("fr-ML")}
             à ${maintenant.toLocaleTimeString("fr-ML",
               { hour: "2-digit", minute: "2-digit" })}</div>
           <div class="det">${d.lignes.length} ${
             cote === "client" ? "client(s)" : "fournisseur(s)"} concerné(s)</div>
         </div>
       </div>`;

  const css = `
  .entete { display:flex; justify-content:space-between;
            border-bottom:2px solid #000; padding-bottom:8px;
            margin-bottom:12px; }
  .soc { font-size:16px; font-weight:bold; }
  .titre { font-size:18px; font-weight:bold; letter-spacing:1px; }
  .det { font-size:10px; color:#555; }
  table { width:100%; border-collapse:collapse; }
  th { background:rgba(0,0,0,.07); border-bottom:2px solid #000; padding:6px 8px;
       text-align:left; font-size:10px; text-transform:uppercase; }
  td { padding:6px 8px; border-bottom:1px solid #e5e5e5;
       vertical-align:top; }
  .rang { color:#999; width:28px; }
  .d { text-align:right; }
  .fort { font-weight:bold; }
  .total { border-top:2px solid #000; background:rgba(0,0,0,.04); }
  .total td { padding:9px 8px; font-size:14px; font-weight:bold; }
  .vide { text-align:center; padding:26px; color:#777; }
  .mention { margin-top:10px; font-size:10px; color:#666;
             border-top:1px solid #ddd; padding-top:6px; }
`;

  const contenu = `
${entete}

${d.lignes.length === 0 ? `
  <p class="vide">${cote === "client"
    ? "Aucune créance ouverte — tous les clients sont à jour."
    : "Aucune dette ouverte — tous les fournisseurs sont réglés."}</p>
` : `
<table>
  <thead>
    <tr>
      <th></th><th>${colTiers}</th>
      <th class="d">Factures</th><th class="d">Reste dû</th>
    </tr>
  </thead>
  <tbody>${lignes}</tbody>
  <tfoot>
    <tr class="total">
      <td colspan="3">${totalLabel}</td>
      <td class="d">${fmt(d.total_general)}</td>
    </tr>
  </tfoot>
</table>
`}

<p class="mention">
  Situation arrêtée à la date d'édition. Les règlements postérieurs n'y
  figurent pas. Montants calculés sur les paiements réellement
  enregistrés.
</p>

${blocSignatures([{ libelle: "Établi par" }, { libelle: "Vérifié par" }])}
`;

  return documentHTML(h, {
    titre: titre,
    papier: "a4",
    marge: "12mm",
    police: 12,
    css,
    contenu,
    script: `<script>window.onload = () => { window.focus(); window.print(); }</script>`,
  });
}

export interface LigneHistorique {
  date_paiement: string;
  numero_facture: string;
  mode: string;
  montant: number;
  /** null : caché à qui ne voit pas les soldes (D64). */
  reste_apres: number | null;
  auteur_nom: string;
  est_annulation: boolean;
  deja_annule: boolean;
}

/**
 * Le « règlement » qu'écrit un retour sur une facture à crédit : la
 * marchandise rendue éteint la dette, aucun argent n'entre. Il fait le
 * reste dû, jamais un total encaissé.
 */
export const MODE_ETEINT_PAR_RETOUR = "retour";

const MOYENS_RECU: Record<string, string> = {
  especes: "Espèces", orange_money: "Orange Money",
  moov_money: "Moov Money", cheque: "Chèque", avoir: "Avoir",
  [MODE_ETEINT_PAR_RETOUR]: "Retour (dette éteinte)",
};

/**
 * Historique des règlements d'un client, tel qu'il est filtré à l'écran.
 *
 * On imprime CE QUI EST AFFICHÉ, critères compris — comme l'historique
 * des mouvements de stock. Un document qui ne correspondrait pas à
 * l'écran d'où il sort ferait douter des deux.
 *
 * Les annulations y figurent, en négatif : c'est justement ce document
 * qu'on tend au client qui conteste, et une correction masquée n'aurait
 * aucune valeur.
 */
export function genererHistoriqueReglementsHTML(
  tiers: { nom: string; code?: string; telephone?: string | null },
  cote: "client" | "fournisseur",
  lignes: LigneHistorique[],
  criteres: string,
  totalDuTiers: number,
  societe: { nom: string; adresse?: string | null; telephone?: string | null },
  h: Habillage = {},
): string {
  const enteteBase64 = h.entete;
  const m = MOTS_HISTO[cote];
  const maintenant = new Date();
  // La dette éteinte par un retour se montre à part : elle n'est pas de
  // l'argent reçu (coeur::calcul::encaisse côté serveur).
  const eteintPeriode = lignes
    .filter(l => l.mode === MODE_ETEINT_PAR_RETOUR)
    .reduce((s, l) => s + l.montant, 0);
  const totalPeriode = lignes.reduce((s, l) => s + l.montant, 0) - eteintPeriode;

  const corps = lignes.map(l => `
    <tr${l.deja_annule ? ' class="barre"' : ""}>
      <td>${fmtDate(l.date_paiement)}</td>
      <td class="mono">${esc(l.numero_facture || "—")}</td>
      <td>${MOYENS_RECU[l.mode] ?? esc(l.mode)}</td>
      <td class="det">${esc(l.auteur_nom)}</td>
      <td class="d ${l.est_annulation ? "rouge" : "fort"}">${fmt(l.montant)}</td>
      <td class="d det">${l.reste_apres === null ? "—" : fmt(l.reste_apres)}</td>
    </tr>`).join("");

  // Avec un en-tête image, l'image remplace le nom et les coordonnées,
  // pas le titre (trouvé par le banc d'écran, 23/09).
  const entete = `<div class="entete">
         <div>
           ${enteteBase64 ? "" : `${blocSociete(societe as Record<string, unknown>, h, 16)}`}
         </div>
         <div style="text-align:right">
           <div class="titre">${m.titre}</div>
           <div class="det">Édité le ${maintenant.toLocaleDateString("fr-ML")}
             à ${maintenant.toLocaleTimeString("fr-ML",
               { hour: "2-digit", minute: "2-digit" })}</div>
           ${criteres ? `<div class="det">${esc(criteres)}</div>` : ""}
         </div>
       </div>`;

  const css = `
  .entete { display:flex; justify-content:space-between;
            border-bottom:2px solid #000; padding-bottom:8px; }
  .soc { font-size:16px; font-weight:bold; }
  .titre { font-size:17px; font-weight:bold; letter-spacing:.5px; }
  .det { font-size:10px; color:#555; }
  .tiers { margin:12px 0 10px; padding:8px 10px; border:1px solid #bbb;
           background:rgba(0,0,0,.02); }
  .lbl { font-size:9px; color:#777; text-transform:uppercase; }
  .nom { font-size:14px; font-weight:bold; }
  table { width:100%; border-collapse:collapse; margin-top:6px; }
  th { background:rgba(0,0,0,.07); border-bottom:2px solid #000; padding:6px 8px;
       text-align:left; font-size:10px; text-transform:uppercase; }
  td { padding:6px 8px; border-bottom:1px solid #e5e5e5; }
  .d { text-align:right; }
  .fort { font-weight:bold; }
  .rouge { color:#c00; font-weight:bold; }
  .mono { font-family:'Courier New',monospace; font-size:11px; }
  .barre td { color:#999; text-decoration:line-through; }
  .total { border-top:2px solid #000; background:rgba(0,0,0,.04); }
  .total td { padding:9px 8px; font-size:13px; font-weight:bold; }
  .du { background:rgba(204,0,0,.05); }
  .du td { padding:9px 8px; font-size:13px; font-weight:bold; color:#c00; }
  .vide { text-align:center; padding:26px; color:#777; }
  .mention { margin-top:10px; font-size:10px; color:#666;
             border-top:1px solid #ddd; padding-top:6px; }
`;

  const contenu = `
${entete}

<div class="tiers">
  <div class="lbl">${m.tiers}</div>
  <div class="nom">${esc(tiers.nom)}${
    tiers.code ? ` <span class="det">· ${esc(tiers.code)}</span>` : ""}</div>
  ${tiers.telephone ? `<div class="det">Tél. ${esc(tiers.telephone)}</div>` : ""}
</div>

${lignes.length === 0 ? `
  <p class="vide">${m.vide}</p>
` : `
<table>
  <thead>
    <tr>
      <th>Date</th><th>Facture</th><th>Moyen</th><th>${m.par}</th>
      <th class="d">Montant</th><th class="d">${m.reste}</th>
    </tr>
  </thead>
  <tbody>${corps}</tbody>
  <tfoot>
    <tr class="total">
      <td colspan="4">${m.total}</td>
      <td class="d">${fmt(totalPeriode)}</td>
      <td></td>
    </tr>
    ${eteintPeriode !== 0 ? `
    <tr>
      <td colspan="4">Dette éteinte par retour (aucun argent reçu)</td>
      <td class="d">${fmt(eteintPeriode)}</td>
      <td></td>
    </tr>` : ""}
    ${totalDuTiers > 0 ? `
    <tr class="du">
      <td colspan="4">${m.solde}</td>
      <td class="d" colspan="2">${fmt(totalDuTiers)}</td>
    </tr>` : ""}
  </tfoot>
</table>
`}

<p class="mention">
  La colonne « ${m.reste.toLowerCase()} » donne le solde de la facture
  concernée juste après ce versement, pas ${m.dette}. Une ligne barrée est
  un versement annulé ; une ligne en rouge est l'annulation elle-même.
</p>

${signaturesReleve(h, [m.gauche, "Pour l'entreprise"], cote)}
`;

  return documentHTML(h, {
    titre: `${m.onglet} — ${tiers.nom}`,
    papier: "a4",
    marge: "12mm",
    police: 12,
    css,
    contenu,
    script: `<script>window.onload = () => { window.focus(); window.print(); }</script>`,
  });
}

export function genererReleveHTML(
  d: DonneesReleve,
  cote: "client" | "fournisseur",
  h: Habillage = {},
): string {
  const enteteBase64 = h.entete;
  const m = MOTS[cote];
  const maintenant = new Date();
  const avecType = cote === "fournisseur";
  // La colonne « Rendu » n'apparaît que si une facture du relevé a une
  // dette éteinte par un retour (D53).
  const avecRendu = d.lignes.some(l => (l.rendu ?? 0) > 0);
  const colonnesAvantReste = 4 + (avecType ? 1 : 0) + (avecRendu ? 1 : 0);

  const lignes = d.lignes.map(l => `
    <tr>
      <td>${fmtDate(l.date)}</td>
      <td class="mono">${esc(l.numero || "—")}</td>
      ${avecType ? `<td>${esc(l.type ?? "")}</td>` : ""}
      <td class="d">${fmt(l.total)}</td>
      ${avecRendu ? `<td class="d">${(l.rendu ?? 0) > 0 ? fmt(l.rendu ?? 0) : "—"}</td>` : ""}
      <td class="d">${fmt(l.paye)}</td>
      <td class="d fort">${fmt(l.reste)}</td>
    </tr>`).join("");

  // Bandeau à en-tête s'il existe : il porte déjà nom, adresse et
  // téléphone, les répéter ferait doublon sur le papier (cf. D4 et le
  // même choix dans genererPDF).
  // Avec un en-tête image, l'image remplace le nom et les coordonnées,
  // pas le titre (trouvé par le banc d'écran, 23/09).
  const entete = `<div class="entete">
         <div>
           ${enteteBase64 ? "" : `${blocSociete(d.societe as Record<string, unknown>, h, 16)}`}
         </div>
         <div style="text-align:right">
           <div class="titre">${m.titre}</div>
           <div class="det">Édité le ${maintenant.toLocaleDateString("fr-ML")}
             à ${maintenant.toLocaleTimeString("fr-ML",
               { hour: "2-digit", minute: "2-digit" })}</div>
         </div>
       </div>`;

  const css = `
  .entete { display:flex; justify-content:space-between;
            border-bottom:2px solid #000; padding-bottom:8px; }
  .soc { font-size:16px; font-weight:bold; }
  .titre { font-size:18px; font-weight:bold; letter-spacing:1px; }
  .det { font-size:10px; color:#555; }
  .tiers { margin:12px 0 10px; padding:8px 10px; border:1px solid #bbb;
           background:rgba(0,0,0,.02); }
  .tiers .lbl { font-size:9px; color:#777; text-transform:uppercase; }
  .tiers .nom { font-size:14px; font-weight:bold; }
  table { width:100%; border-collapse:collapse; margin-top:6px; }
  th { background:rgba(0,0,0,.07); border-bottom:2px solid #000; padding:6px 8px;
       text-align:left; font-size:10px; text-transform:uppercase; }
  td { padding:6px 8px; border-bottom:1px solid #e5e5e5; }
  .d { text-align:right; }
  .fort { font-weight:bold; }
  .mono { font-family:'Courier New',monospace; font-size:11px; }
  .total { border-top:2px solid #000; background:rgba(0,0,0,.04); }
  .total td { padding:9px 8px; font-size:14px; font-weight:bold; }
  .avoir td { color:#0a7; font-weight:normal; }
  .vide { text-align:center; padding:26px; color:#777; }
  .mention { margin-top:10px; font-size:10px; color:#666;
             border-top:1px solid #ddd; padding-top:6px; }
`;

  const contenu = `
${entete}

<div class="tiers">
  <div class="lbl">${m.tiers}</div>
  <div class="nom">${esc(d.tiers.nom)}${
    d.tiers.code ? ` <span class="det">· ${esc(d.tiers.code)}</span>` : ""}</div>
  ${d.tiers.telephone ? `<div class="det">Tél. ${esc(d.tiers.telephone)}</div>` : ""}
  ${d.tiers.adresse ? `<div class="det">${esc(d.tiers.adresse)}</div>` : ""}
</div>

${d.lignes.length === 0 ? `
  <p class="vide">Aucune somme due à ce jour.</p>
` : `
<table>
  <thead>
    <tr>
      <th>Date</th><th>Pièce</th>
      ${avecType ? "<th>Nature</th>" : ""}
      <th class="d">Total</th>${avecRendu ? `<th class="d">Rendu</th>` : ""}<th class="d">Réglé</th><th class="d">Reste dû</th>
    </tr>
  </thead>
  <tbody>${lignes}</tbody>
  <tfoot>
    ${d.avoirs > 0 ? `
    <tr class="avoir">
      <td colspan="${colonnesAvantReste}">Avoirs disponibles à déduire</td>
      <td class="d">− ${fmt(d.avoirs)}</td>
    </tr>` : ""}
    <tr class="total">
      <td colspan="${colonnesAvantReste}">${m.total}</td>
      <td class="d">${fmt(d.net_du)}</td>
    </tr>
  </tfoot>
</table>
`}

${signaturesReleve(h, [m.gauche, m.droite], cote)}
`;

  return documentHTML(h, {
    titre: `${m.titre} — ${d.tiers.nom}`,
    papier: "a4",
    mention: mention(h, m.mention),
    marge: "12mm",
    police: 12,
    css,
    contenu,
    script: `<script>window.onload = () => { window.focus(); window.print(); }</script>`,
  });
}
