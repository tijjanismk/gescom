// lib/genererPDF.ts — Génération PDF via impression HTML → PDF navigateur
// Pas de dépendance externe — utilise window.print() avec CSS @page
//
// v3 (A-2, D17) : UN générateur par genre, une mise en page fixe. Ce
// qui varie d'une boutique à l'autre vient de l'HABILLAGE — images de la
// société et réglage du genre (Paramètres → Documents), voir
// lib/impression.ts.

import {
  type Habillage, type PageDoc, blocSociete, mention, documentHTML,
  blocSignatures, blocMontantLettres, dateHeure, esc, pourGenre, SCRIPT_IMPRESSION,
} from "@/lib/impression";
import type { ReglagesDocuments } from "@/lib/documents";
import { choixImpression } from "@/lib/colonnes";

/** Formats d'impression. Un seul generateur pour toutes les pieces. */
export type FormatImpression =
  | "a4" | "a5" | "thermique_58" | "thermique_80"
  // Bon de sortie : le meme document SANS AUCUN montant, remis au
  // client pour le magasinier. La ou le magasin est separe de la
  // caisse, celui qui encaisse n'est pas celui qui delivre ; le bon
  // est la seule piece qui circule entre les deux.
  | "bon_sortie"
  // Facture ET bon dans UN document : une seule boite de dialogue.
  | "a4_et_bon"
  | "a5_et_bon";

export interface DonneesPiece {
  piece: any;
  lignes: any[];
  societe: any;
  totaux: any;
}

function fmt(n: number, devise = "FCFA"): string {
  return new Intl.NumberFormat("fr-ML").format(n) + " " + esc(devise);
}

/**
 * L'acompte imprimé : l'argent réellement versé (`totaux.encaisse`,
 * calculé par le serveur). `total_paye` compte aussi la dette éteinte
 * par un retour et la part réglée par avoir (`regle_par_avoir`) — il
 * fait le reste dû, pas l'acompte. Un serveur plus
 * ancien sans `encaisse` retombe sur `total_paye`, comme avant.
 */
function acompteRecu(totaux: any): number {
  return totaux.encaisse ?? totaux.total_paye ?? 0;
}

/**
 * Gescom simplifié (D72) : les retours d'une facture, dits sur son papier.
 * `totaux.retour` vient du serveur, en simplifié seulement ; absent, le
 * papier ne change pas.
 */
export function lignesDuRetour(totaux: any): [string, number][] {
  const r = totaux?.retour;
  if (!r) return [];
  const lignes: [string, number][] = [
    // « Remboursée » seulement si quelque chose a été rendu : une vente à
    // crédit jamais payée est rendue, personne n'a rien reçu.
    [!r.tout ? "Marchandise rendue"
      : Number(r.argent) > 0 || Number(r.cheque) > 0 ? "FACTURE REMBOURSÉE — marchandise rendue"
      : "TOUTE LA MARCHANDISE EST RENDUE", -(Number(r.rendue) || 0)],
    ["Marchandise échangée", Number(r.echangee) || 0],
    // Ce que l'échange a retiré de la dette : le reste a déjà sa ligne.
    ["Échange déduit de la dette", -Math.max(0, (Number(totaux.eteint_par_retour) || 0) - (Number(r.rendue) || 0))],
    ["Rendu au client en argent", Number(r.argent) || 0],
    ["Chèque rendu au client", Number(r.cheque) || 0],
  ];
  return lignes.filter(([, m]) => m !== 0);
}
function fmtDate(iso: string): string {
  return new Date(iso).toLocaleDateString("fr-ML", {
    day: "2-digit", month: "2-digit", year: "numeric",
  });
}

/**
 * Date ET heure.
 *
 * Deux ventes du meme jour au meme client se distinguent mal sur une
 * facture qui ne porte que la date. L'heure permet de retrouver
 * l'operation dans le journal et de trancher une contestation.
 */
function fmtDateHeure(iso: string): string {
  const d = new Date(iso);
  return d.toLocaleDateString("fr-ML", {
    day: "2-digit", month: "2-digit", year: "numeric",
  }) + " à " + d.toLocaleTimeString("fr-ML", {
    hour: "2-digit", minute: "2-digit",
  });
}

const TITRES: Record<string, string> = {
  devis:                    "DEVIS",
  proforma:                 "FACTURE PROFORMA",
  commande_client:          "BON DE COMMANDE",
  bon_livraison:            "BON DE LIVRAISON",
  facture:                  "FACTURE",
  facture_acompte:          "FACTURE D'ACOMPTE",
  avoir_client:             "AVOIR",
  bon_commande_fournisseur: "BON DE COMMANDE",
  bon_reception:            "BON DE RÉCEPTION",
  facture_fournisseur:      "FACTURE FOURNISSEUR",
  avoir_fournisseur:        "AVOIR FOURNISSEUR",
};

// =====================================================================
//  Générer HTML A4 / A5
// =====================================================================

/** Un habillage vide : la mise en page d'usine, sans image. */
const NU: Habillage = {};

/** Le contenu d'une pièce et le réglage de sa page, sans les assembler. */
function pieceEnPage(
  donnees: DonneesPiece,
  format: "a4" | "a5",
  h: Habillage,
): { page: Omit<PageDoc, "contenu">; contenu: string } {
  const { piece, lignes, societe, totaux } = donnees;
  const devise = societe.devise ?? "FCFA";
  const titre = TITRES[piece.type_piece] ?? "PIÈCE COMMERCIALE";
  const isA5 = format === "a5";
  const r = h.reglage;

  const avecEntete = !!h.entete;
  // D58 : les colonnes gardées avec la pièce, sinon celles du genre ;
  // une colonne n'apparaît que cochée. Sans TVA, pas un mot de TVA.
  const choix = choixImpression(piece.colonnes ?? r?.colonnes, !!r?.recap_tva, lignes);
  const hasTVA = choix.documentATva;
  const colRemise = choix.remise;
  const colTVA = choix.tva;
  const recapTVA = choix.recapTva;
  const colRef = choix.reference;
  // Colonne remise cachée : la remise se dit sous la désignation, sinon
  // P.U. × Qté ne tombe pas sur le montant (garde-fou D58).
  const remiseEnLigne = choix.remiseSousDesignation;

  function lignesTableau(): string {
    return lignes.map((l: any, i: number) => {
      const tva_pct = l.taux_tva ? (l.taux_tva * 100).toFixed(0) + "%" : "—";
      return `
        <tr style="background:${i % 2 === 0 ? "transparent" : "rgba(0,0,0,.025)"};border-bottom:1px solid #eee">
          ${colRef ? `<td style="padding:5px 6px;font-family:monospace;font-size:10px;color:#555">${esc(l.article_reference ?? "—")}</td>` : ""}
          <td style="padding:5px 6px">${esc(l.article_nom)}
            ${remiseEnLigne && l.remise_pct > 0
              ? `<br><small style="color:#888">Remise ${l.remise_pct}%</small>`
              : ""}
          </td>
          <td style="text-align:center;padding:5px 4px">
            ${l.quantite % 1 === 0 ? l.quantite : l.quantite.toFixed(2)} ${esc(l.unite_libelle)}
          </td>
          <td style="text-align:right;padding:5px 4px">${fmt(l.prix_unitaire, devise)}</td>
          ${colRemise ? `<td style="text-align:center;padding:5px 4px;color:#e65c00">${l.remise_pct > 0 ? l.remise_pct + "%" : "—"}</td>` : ""}
          ${colTVA ? `<td style="text-align:center;padding:5px 4px;color:#555">${tva_pct}</td>` : ""}
          <td style="text-align:right;padding:5px 4px;font-weight:600">
            ${fmt(l.montant_ht, devise)}
          </td>
        </tr>`;
    }).join("");
  }

  function totauxHTML(): string {
    const rows = [];
    // HT seulement si TVA présente
    if (hasTVA && totaux.total_ht > 0) {
      rows.push(`<tr>
        <td style="padding:3px 8px;color:#555">Total HT</td>
        <td style="padding:3px 8px;text-align:right">${fmt(totaux.total_ht, devise)}</td>
      </tr>`);
    }
    // Remise
    if (totaux.remise_montant > 0) {
      rows.push(`<tr>
        <td style="padding:3px 8px;color:#e65c00">Remise (${piece.remise_globale}%)</td>
        <td style="padding:3px 8px;text-align:right;color:#e65c00">
          −${fmt(totaux.remise_montant, devise)}
        </td>
      </tr>`);
    }
    // TVA seulement si active
    if (hasTVA && totaux.total_tva > 0) {
      rows.push(`<tr>
        <td style="padding:3px 8px;color:#1a56db">TVA</td>
        <td style="padding:3px 8px;text-align:right;color:#1a56db">
          ${fmt(totaux.total_tva, devise)}
        </td>
      </tr>`);
    }
    // Total
    rows.push(`<tr style="border-top:2px solid #000;background:rgba(0,0,0,.04)">
      <td style="padding:7px 8px;font-weight:bold;font-size:13px">
        ${hasTVA && totaux.total_tva > 0 ? "TOTAL TTC" : "TOTAL"}
      </td>
      <td style="padding:7px 8px;text-align:right;font-weight:bold;font-size:14px">
        ${fmt(totalAPayer, devise)}
      </td>
    </tr>`);

    // D72 : ce qui est revenu et ce qui a été rendu. Une facture
    // remboursée ne se relit pas comme une facture payée.
    for (const [nom, montant] of lignesDuRetour(totaux)) {
      rows.push(`<tr>
        <td style="padding:3px 8px;font-weight:bold">${nom}</td>
        <td style="padding:3px 8px;text-align:right;font-weight:bold">${fmt(montant, devise)}</td>
      </tr>`);
    }

    // Acompte et reste du : affiches des qu'il reste quelque chose a
    // payer, meme sans acompte. Le client doit lire sur son document ce
    // qu'il doit encore — c'est la premiere source de litige.
    if (totaux.reste_du > 0 && piece.type_piece === "facture") {
      // « Acompte reçu » = l'argent versé, seulement. La dette éteinte
      // par un retour a sa propre ligne : le client n'a rien payé.
      if (acompteRecu(totaux) > 0) {
        rows.push(`<tr>
          <td style="padding:3px 8px;color:#555">Acompte reçu</td>
          <td style="padding:3px 8px;text-align:right">
            −${fmt(acompteRecu(totaux), devise)}
          </td>
        </tr>`);
      }
      // Déjà dit par « Marchandise rendue » (D72) : pas deux fois.
      if ((totaux.eteint_par_retour ?? 0) > 0 && !totaux.retour) {
        rows.push(`<tr>
          <td style="padding:3px 8px;color:#555">Éteint par retour</td>
          <td style="padding:3px 8px;text-align:right">
            −${fmt(totaux.eteint_par_retour, devise)}
          </td>
        </tr>`);
      }
      if ((totaux.regle_par_avoir ?? 0) > 0) {
        rows.push(`<tr>
          <td style="padding:3px 8px;color:#555">Réglé par avoir</td>
          <td style="padding:3px 8px;text-align:right">
            −${fmt(totaux.regle_par_avoir, devise)}
          </td>
        </tr>`);
      }
      rows.push(`<tr style="border-top:1px solid #000;background:rgba(204,0,0,.05)">
        <td style="padding:7px 8px;font-weight:bold;color:#c00">RESTE DÛ</td>
        <td style="padding:7px 8px;text-align:right;font-weight:bold;color:#c00">
          ${fmt(totaux.reste_du, devise)}
        </td>
      </tr>`);
    }
    return rows.join("");
  }

  /**
   * Base HT et TVA par taux — la question du comptable, sous les totaux.
   * Pas de colonne TTC : le total TTC imprimé suit l'arrondi du prix
   * unitaire (une facture d'avant le 25/12/2026), et une somme par taux
   * qui s'en écarterait d'un franc sèmerait le doute.
   *
   * `totaux.par_taux` vient du serveur, remise globale déduite : ses
   * sommes sont le net et la TVA des totaux (H1). Les lignes, elles, sont
   * d'avant cette remise ; elles ne servent qu'à l'aperçu des réglages,
   * dont l'exemple n'en a pas.
   */
  function recapitulatifTVA(): string {
    const parTaux = new Map<number, { ht: number; tva: number }>();
    for (const l of totaux.par_taux ?? lignes) {
      const t = Number(l.taux ?? l.taux_tva) || 0;
      const x = parTaux.get(t) ?? { ht: 0, tva: 0 };
      x.ht += Number(l.montant_ht) || 0;
      x.tva += Number(l.montant_tva) || 0;
      parTaux.set(t, x);
    }
    const lignesRecap = [...parTaux.entries()].sort((a, b) => a[0] - b[0]).map(([t, x]) => `
      <tr>
        <td style="padding:3px 8px">${(t * 100).toFixed(0)} %</td>
        <td style="padding:3px 8px;text-align:right">${fmt(x.ht, devise)}</td>
        <td style="padding:3px 8px;text-align:right">${fmt(x.tva, devise)}</td>
      </tr>`).join("");
    return `
      <table class="doc-recap-tva" style="border-collapse:collapse;font-size:10px;margin:0 0 8px auto;min-width:260px">
        <thead><tr style="background:rgba(0,0,0,.06)">
          <th style="padding:3px 8px;text-align:left">Taux</th>
          <th style="padding:3px 8px;text-align:right">Base HT</th>
          <th style="padding:3px 8px;text-align:right">TVA</th>
        </tr></thead>
        <tbody>${lignesRecap}</tbody>
      </table>`;
  }

  const totalAPayer = hasTVA ? totaux.total_ttc : totaux.total_net;
  const montantLettres = r ? r.montant_lettres : piece.type_piece === "facture";

  /** Le corps de la pièce : ce qui s'écrit entre l'en-tête et le pied. */
  function corps(): string {
    return `
      <div style="display:flex;justify-content:space-between;align-items:flex-start;margin-bottom:14px">
        <div>
          ${avecEntete ? "" : blocSociete(societe, h, isA5 ? 14 : 17)}
        </div>
        <div style="text-align:right">
          <div class="doc-titre" style="font-size:15px;font-weight:bold;color:#333">${titre}</div>

          <div style="margin-top:4px">N° <strong>${esc(piece.numero)}</strong></div>
          ${piece.reference ? `<div style="font-size:10px;color:#555">Réf. : ${esc(piece.reference)}</div>` : ""}
          <div style="font-size:10px;color:#555">Date : ${fmtDateHeure(piece.date_piece)}</div>
          ${piece.date_echeance
            ? `<div style="font-size:10px;color:#e65c00">Échéance : ${fmtDate(piece.date_echeance)}</div>`
            : ""}
        </div>
      </div>

      <!-- Le cadre du tiers : c'est lui qu'on cherche des yeux sur une
           facture. Plus large et plus aere en A4 (la page le permet). -->
      <div class="doc-tiers" style="margin-bottom:14px;padding:${isA5 ? "9px 12px" : "12px 16px"};
                  border:1px solid #ccc;border-radius:4px;display:inline-block;
                  min-width:${isA5 ? "52%" : "48%"};max-width:100%;overflow-wrap:anywhere">
        <!-- Un nom tres long : le cadre s'elargit jusqu'a la page, puis le
             nom passe a la ligne — meme un mot sans espace (overflow-wrap). -->
        <div style="font-size:${isA5 ? 9 : 10}px;color:#777;text-transform:uppercase;margin-bottom:3px">
          ${piece.tiers_type === "fournisseur" ? "Fournisseur" : "Client"}
        </div>
        <div style="font-weight:bold;font-size:${isA5 ? 12 : 14}px">${esc(piece.client_nom)}</div>
        ${[
          piece.client_code ? esc(piece.client_code) : "",
          piece.client_telephone ? `Tél : ${esc(piece.client_telephone)}` : "",
          piece.client_adresse ? esc(piece.client_adresse) : "",
          piece.client_nif ? `NIF : ${esc(piece.client_nif)}` : "",
        ].filter(Boolean).map(l => `<div style="font-size:${isA5 ? 10 : 11}px;color:#444;margin-top:1px">${l}</div>`).join("")}
      </div>

      <table class="doc-lignes" style="width:100%;border-collapse:collapse;margin:10px 0">
        <thead>
          <tr style="background:rgba(0,0,0,.06);border-bottom:2px solid #000">
            ${colRef ? '<th style="text-align:left;padding:5px 6px;font-size:11px">Réf.</th>' : ""}
            <th style="text-align:left;padding:5px 6px;font-size:11px">Désignation</th>
            <th style="text-align:center;padding:5px 4px;font-size:11px">Qté</th>
            <th style="text-align:right;padding:5px 4px;font-size:11px">P.U.</th>
            ${colRemise ? '<th style="text-align:center;padding:5px 4px;font-size:11px">Remise</th>' : ""}
            ${colTVA ? '<th style="text-align:center;padding:5px 4px;font-size:11px">TVA</th>' : ""}
            <th style="text-align:right;padding:5px 4px;font-size:11px">${hasTVA ? "Montant HT" : "Montant"}</th>
          </tr>
        </thead>
        <tbody>${lignesTableau()}</tbody>
      </table>

      <div style="display:flex;justify-content:flex-end;margin-bottom:10px;page-break-inside:avoid">
        <table style="border-collapse:collapse;min-width:230px">
          ${totauxHTML()}
        </table>
      </div>

      ${recapTVA ? recapitulatifTVA() : ""}
      ${montantLettres ? blocMontantLettres(titre, totalAPayer) : ""}

      ${piece.note ? `
        <div style="border-top:1px solid #ddd;padding-top:6px;margin-top:6px;
                    font-size:10px;color:#555;font-style:italic">
          ${esc(piece.note)}
        </div>` : ""}

      ${blocSignatures(r ? r.signatures : SIGNATURES_USINE(piece.type_piece))}`;
  }

  return {
    page: {
      titre: `${titre} ${piece.numero ?? ""}`,
      papier: isA5 ? "a5" : "a4",
      marge: isA5 ? "10mm" : "14mm",
      // Le commerçant peut y mettre du gras et des retours à la ligne,
      // rien d'autre (`enrichirMention`).
      mention: mention(h, societe.pied_facture ?? "Merci de votre confiance"),
      imprimeLe: fmtDateHeure(new Date().toISOString()),
      script: SCRIPT_IMPRESSION,
    },
    contenu: corps(),
  };
}

/** Une pièce en A4 / A5 : l'en-tête et le pied répétés sur chaque page. */
export function genererPieceHTML(
  donnees: DonneesPiece,
  format: "a4" | "a5" = "a4",
  h: Habillage = NU,
): string {
  const { page, contenu } = pieceEnPage(donnees, format, h);
  return documentHTML(h, { ...page, contenu });
}

/**
 * Les signatures d'usine, quand aucun réglage n'a pu être lu : celles
 * du générateur historique, par famille. Un réglage illisible ne doit
 * jamais faire sortir une facture sans ses signatures.
 */
function SIGNATURES_USINE(typePiece: string) {
  const [g, d] =
    typePiece === "bon_livraison" || typePiece === "bon_reception"
      ? ["Le chauffeur", "Le réceptionnaire"]
      : typePiece === "facture" || typePiece === "facture_acompte"
        ? ["Pour acquit", "Le fournisseur"]
        : ["Le vendeur", "Le client"];
  return [{ libelle: g }, { libelle: d }];
}

// =====================================================================
//  Point d'entree unique
// =====================================================================

/**
 * Genere le HTML d'une piece dans le format demande.
 *
 * `h` est l'habillage du genre de la pièce ; `reglages` (facultatif)
 * sert au bon de sortie, qui prend les signatures du bon de livraison.
 */
export function genererImpression(
  donnees: DonneesPiece,
  format: FormatImpression,
  h: Habillage & { reglages?: ReglagesDocuments | null } = NU,
): string {
  const hBon = pourGenre(h, "bon_livraison");
  switch (format) {
    case "thermique_58": return genererTicketThermique(donnees, pourGenre(h, "ticket"), 58);
    case "thermique_80": return genererTicketThermique(donnees, pourGenre(h, "ticket"), 80);
    case "bon_sortie":   return genererBonSortieHTML(donnees, hBon);
    case "a4_et_bon":    return genererFactureEtBonHTML(donnees, "a4", h, hBon);
    case "a5_et_bon":    return genererFactureEtBonHTML(donnees, "a5", h, hBon);
    case "a5":           return genererPieceHTML(donnees, "a5", h);
    default:             return genererPieceHTML(donnees, "a4", h);
  }
}

// =====================================================================
//  Ticket thermique 58 / 80mm
// =====================================================================

export function genererTicketThermique(
  donnees: DonneesPiece,
  h: Habillage = NU,
  largeurMm: 58 | 80 = 80,
): string {
  // Le ticket ignore en-tête et pied images (largeur) et garde le nom et
  // le téléphone (A2) : un ticket est un ticket.
  const logoBase64 = h.logo;
  const { piece, lignes, societe, totaux } = donnees;
  const devise = societe.devise ?? "F";
  const titre = TITRES[piece.type_piece] ?? "FACTURE";

  const lignesHTML = lignes.map((l: any) => {
    const montant = new Intl.NumberFormat("fr-ML").format(l.montant_ht);
    const qte = l.quantite % 1 === 0 ? l.quantite : l.quantite.toFixed(2);
    const tva_pct = l.taux_tva ? `(TVA ${(l.taux_tva * 100).toFixed(0)}%)` : "";
    return `
      <div style="margin:3px 0">
        <div style="font-weight:bold">${esc(l.article_nom)} ${tva_pct}</div>
        <div style="display:flex;justify-content:space-between">
          <span>${qte} ${esc(l.unite_libelle)} × ${new Intl.NumberFormat("fr-ML").format(l.prix_unitaire)}</span>
          <span>${montant} ${esc(devise)}</span>
        </div>
        ${l.remise_pct > 0
          ? `<div style="color:#888;font-size:10px">Remise ${l.remise_pct}%</div>`
          : ""}
      </div>
      <div style="border-top:1px dashed #ccc;margin:2px 0"></div>`;
  }).join("");

  return `<!DOCTYPE html>
<html lang="fr">
<head>
  <meta charset="UTF-8">
  <title>${titre} ${esc(piece.numero)}</title>
  <style>
    * { margin:0; padding:0; box-sizing:border-box; }
    body {
      font-family: 'Courier New', monospace;
      font-size: 11px;
      color: #000;
      width: ${largeurMm === 58 ? "52mm" : "72mm"};
      padding: ${largeurMm === 58 ? "3mm 2mm" : "4mm 3mm"};
    }
    @media print {
      body { margin:0; }
      @page { size: ${largeurMm}mm auto; margin: 2mm; }
    }
  </style>
</head>
<body>
  ${logoBase64
    ? `<div style="text-align:center;margin-bottom:4px">
         <img src="${esc(logoBase64)}" style="max-height:40px;max-width:60mm;object-fit:contain"/>
       </div>`
    : ""}
  <div style="text-align:center;font-weight:bold;font-size:13px">${esc(societe.nom)}</div>
  ${societe.adresse ? `<div style="text-align:center;font-size:10px">${esc(societe.adresse)}</div>` : ""}
  ${societe.telephone ? `<div style="text-align:center;font-size:10px">Tél: ${esc(societe.telephone)}</div>` : ""}
  <div style="border-top:1px solid #000;margin:4px 0"></div>
  <div style="text-align:center;font-weight:bold">${titre}</div>
  ${h.duplicata
    // Pas de filigrane sur un rouleau : la mention seule, bien visible.
    ? `<div style="text-align:center;font-weight:bold;margin:2px 0">*** DUPLICATA ***</div>
       <div style="text-align:center;font-size:10px">Original du ${dateHeure(h.duplicata.originalLe)}</div>`
    : ""}
  <div style="display:flex;justify-content:space-between">
    <span>N° ${esc(piece.numero)}</span>
    <span>${fmtDateHeure(piece.date_piece)}</span>
  </div>
  <div style="font-size:10px">Client: ${esc(piece.client_nom)}</div>
  <div style="border-top:1px dashed #000;margin:4px 0"></div>
  ${lignesHTML}
  <div style="border-top:1px solid #000;margin:4px 0"></div>
  ${totaux.remise_montant > 0 ? `
    <div style="display:flex;justify-content:space-between">
      <span>Sous-total HT</span><span>${fmt(totaux.total_ht, devise)}</span>
    </div>
    <div style="display:flex;justify-content:space-between;color:#888">
      <span>Remise</span><span>−${fmt(totaux.remise_montant, devise)}</span>
    </div>` : ""}
  ${totaux.total_tva > 0 ? `
    <div style="display:flex;justify-content:space-between;color:#1a56db">
      <span>TVA</span><span>${fmt(totaux.total_tva, devise)}</span>
    </div>` : ""}
  <div style="border-top:1px solid #000;margin:4px 0"></div>
  <div style="display:flex;justify-content:space-between;font-weight:bold;font-size:14px">
    <span>${totaux.total_tva > 0 ? "TOTAL TTC" : "TOTAL"}</span>
    <span>${fmt(totaux.total_ttc, devise)}</span>
  </div>
  ${lignesDuRetour(totaux).map(([nom, montant]) => `
    <div style="display:flex;justify-content:space-between;font-weight:bold">
      <span>${nom}</span><span>${fmt(montant, devise)}</span>
    </div>`).join("")}
  ${totaux.reste_du > 0 && piece.type_piece === "facture" ? `
    ${acompteRecu(totaux) > 0 ? `
      <div style="display:flex;justify-content:space-between">
        <span>Acompte reçu</span><span>−${fmt(acompteRecu(totaux), devise)}</span>
      </div>` : ""}
    ${(totaux.eteint_par_retour ?? 0) > 0 && !totaux.retour ? `
      <div style="display:flex;justify-content:space-between">
        <span>Éteint par retour</span><span>−${fmt(totaux.eteint_par_retour, devise)}</span>
      </div>` : ""}
    ${(totaux.regle_par_avoir ?? 0) > 0 ? `
      <div style="display:flex;justify-content:space-between">
        <span>Réglé par avoir</span><span>−${fmt(totaux.regle_par_avoir, devise)}</span>
      </div>` : ""}
    <div style="border-top:1px solid #000;margin:3px 0"></div>
    <div style="display:flex;justify-content:space-between;font-weight:bold">
      <span>RESTE DÛ</span><span>${fmt(totaux.reste_du, devise)}</span>
    </div>` : ""}
  <div style="border-top:1px dashed #000;margin:4px 0"></div>
  <div style="text-align:center;font-size:10px;margin-top:4px">
    ${mention(h, societe.pied_facture ?? "Merci de votre confiance !")}
  </div>
  <div style="text-align:center;font-size:9px;color:#888;margin-top:2px">
    ${fmtDate(new Date().toISOString())}
    ${new Date().toLocaleTimeString("fr-ML", { hour: "2-digit", minute: "2-digit" })}
  </div>
  ${SCRIPT_IMPRESSION}
</body>
</html>`;
}
// =====================================================================
//  Bon de sortie — sans aucun montant
// =====================================================================
//
// Cas d'usage : tout commerce dont le magasin est separe de la
// caisse. Le client paie au comptoir, repart avec ce bon, et le
// magasinier ne delivre la marchandise que contre ce papier signe.
//
// INVARIANT : aucun prix, aucun total, aucune TVA. Le magasinier n'a
// pas a connaitre les montants, et le client ne doit pas pouvoir
// presenter ce bon comme une facture. Un seul chiffre y figure : la
// quantite.
//
// Le bon porte le NUMERO DE LA FACTURE, pas le sien : c'est ce qui
// permet au magasinier de remonter a la vente. Aucune piece n'est
// creee en base — c'est une vue, pas un document commercial de plus.
//
// Toutes les classes sont prefixees `bs-` et tous les selecteurs sont
// scopes sous `.bs-page` : le bon doit pouvoir cohabiter avec la
// facture DANS LE MEME DOCUMENT sans deteindre sur elle.

const STYLES_BON_SORTIE = `
  /* La page (bandeaux répétés, marges) est celle de documentHTML : le
     bon n'en porte plus aucune. */
  .bs-page { font-size:12px; }
  .bs-entete { display:flex; justify-content:space-between;
               align-items:flex-start;
               border-bottom:2px solid #000; padding-bottom:8px; }
  .bs-soc { font-size:15px; font-weight:bold; }
  .bs-soc-det { font-size:10px; color:#555; }
  /* Le titre doit se lire d'un coup d'oeil au magasin, souvent dans
     une lumiere mediocre. */
  .bs-titre { font-size:20px; font-weight:bold; letter-spacing:1px;
              text-align:right; line-height:1.1; }
  .bs-ref { font-size:12px; text-align:right; margin-top:3px; }
  .bs-ref strong { font-size:14px; }
  /* La propriete gap n'est pas honoree par tous les moteurs
     d'impression : marge explicite plutot que d'en dependre. */
  .bs-client { margin:10px 0 8px; padding:6px 8px; border:1px solid #bbb;
               display:flex; align-items:baseline; }
  .bs-client > div { margin-right:28px; }
  .bs-client > div:last-child { margin-right:0; }
  .bs-lbl { font-size:9px; color:#777; text-transform:uppercase; }

  .bs-page table { width:100%; border-collapse:collapse; margin-top:4px; }
  .bs-page th { background:rgba(0,0,0,.07); border-bottom:2px solid #000;
                padding:6px 5px; font-size:11px; text-align:left; }
  .bs-page td { padding:6px 5px; border-bottom:1px solid #ddd; }
  .bs-c-num { width:7%; text-align:center; color:#777; }
  .bs-c-des { width:48%; font-weight:600; }
  /* Quantite en gros : c'est le seul chiffre du document, et celui sur
     lequel une erreur coute de la marchandise. */
  .bs-c-qte { width:13%; text-align:right; font-size:15px; font-weight:bold; }
  .bs-c-uni { width:14%; }
  .bs-c-srv { width:18%; border-left:1px solid #ddd; }

  .bs-recap { margin-top:6px; font-size:11px; color:#555; }
  .bs-pied { padding-top:10px; page-break-inside:avoid; }
  .bs-signatures { display:flex; margin-top:14px; }
  .bs-sig { flex:1; border:1px solid #999; padding:6px 8px 26px;
            margin-right:14px; }
  .bs-sig:last-child { margin-right:0; }
  .bs-mention { margin-top:8px; font-size:10px; color:#666;
                border-top:1px solid #ddd; padding-top:6px;
                text-align:center; }
`;

/**
 * Les cadres à signer des bons (sortie, échange) : un cadre par
 * signature réglée pour le bon de livraison, le cachet dedans. Sans
 * réglage lisible, ceux du générateur historique.
 */
function cadresSignature(h: Habillage, usine: string[], classe: string, classeLbl: string): string {
  const sigs = h.reglage
    ? h.reglage.signatures
    : usine.map(libelle => ({ libelle, image: null }));
  return sigs.filter(s => s.libelle.trim()).map(s => `
        <div class="${classe}"><span class="${classeLbl}">${esc(s.libelle)}</span>
          ${s.image ? `<div style="text-align:center"><img src="${esc(s.image)}" alt="" style="max-height:16mm;max-width:100%;object-fit:contain"/></div>` : ""}
        </div>`).join("");
}

/** Corps du bon, sans balise html — reutilisable dans un document mixte. */
function corpsBonSortie(
  donnees: DonneesPiece,
  h: Habillage = NU,
): string {
  const { piece, lignes, societe } = donnees;
  const avecEntete = !!h.entete;

  const lignesHTML = lignes.map((l: any, i: number) => {
    const qte = l.quantite % 1 === 0 ? l.quantite : l.quantite.toFixed(2);
    return `
      <tr style="background:${i % 2 === 0 ? "transparent" : "rgba(0,0,0,.03)"}">
        <td class="bs-c-num">${i + 1}</td>
        <td class="bs-c-des">${esc(l.article_nom)}</td>
        <td class="bs-c-qte">${qte}</td>
        <td class="bs-c-uni">${esc(l.unite_libelle)}</td>
        <td class="bs-c-srv"></td>
      </tr>`;
  }).join("");

  const nb = lignes.length;
  const totalQte = lignes.reduce(
    (s: number, l: any) => s + (Number(l.quantite) || 0), 0);

  return `
  <div class="bs-page">
    <div class="bs-entete">
      <div>
        ${avecEntete ? "" : blocSociete(societe, h, 15)}
      </div>
      <div>
        <div class="bs-titre">BON DE SORTIE</div>
        <div class="bs-ref">
          Facture n° <strong>${esc(piece.numero)}</strong><br>
          <span style="font-size:11px;color:#555">
            ${fmtDateHeure(piece.date_piece)}
          </span>
        </div>
      </div>
    </div>

    <div class="bs-client">
      <div>
        <div class="bs-lbl">Client</div>
        <div style="font-weight:bold;font-size:13px">${esc(piece.client_nom)}</div>
      </div>
      ${piece.client_telephone
        ? `<div><div class="bs-lbl">Téléphone</div>
             <div>${esc(piece.client_telephone)}</div></div>`
        : ""}
    </div>

    <table>
      <thead>
        <tr>
          <th class="bs-c-num">#</th>
          <th class="bs-c-des">Désignation</th>
          <th class="bs-c-qte" style="text-align:right">Qté</th>
          <th class="bs-c-uni">Unité</th>
          <th class="bs-c-srv">Servi</th>
        </tr>
      </thead>
      <tbody>${lignesHTML}</tbody>
    </table>

    <div class="bs-recap">
      ${nb} article${nb > 1 ? "s" : ""} ·
      ${totalQte % 1 === 0 ? totalQte : totalQte.toFixed(2)} unité(s) au total
    </div>

    ${piece.note
      ? `<div style="margin-top:8px;font-size:11px;font-style:italic;color:#555">
           ${esc(piece.note)}</div>`
      : ""}

    <div class="bs-pied">
      <div class="bs-signatures">
        ${cadresSignature(h, ["Le magasinier (nom et signature)", "Le client (reçu la marchandise)"], "bs-sig", "bs-lbl")}
      </div>
      <div class="bs-mention">
        Ce bon ne vaut pas facture et ne porte aucun montant.
        À remettre au magasinier contre la marchandise.
      </div>
    </div>
  </div>`;
}

/** Bon de sortie seul, en A5. */
export function genererBonSortieHTML(
  donnees: DonneesPiece,
  h: Habillage = NU,
): string {
  return documentHTML(h, {
    titre: `Bon de sortie ${donnees.piece.numero ?? ""}`,
    papier: "a5",
    marge: "12mm",
    // Sa mention (« ne vaut pas facture ») est dans son corps.
    mention: null,
    police: 12,
    css: STYLES_BON_SORTIE,
    contenu: corpsBonSortie(donnees, h),
    script: SCRIPT_IMPRESSION,
  });
}

/**
 * Facture ET bon de sortie dans UN SEUL document, deux pages.
 *
 * Pourquoi pas deux impressions enchainees : `imprimer_facture` ferme
 * toute fenetre `impression_*` avant d'ouvrir la sienne. La seconde
 * impression tuerait donc la boite de dialogue de la premiere avant que
 * le caissier ait clique. Un document, une boite de dialogue, deux
 * pages — et le bon sort a la suite sans qu'on ait rien a enchainer.
 *
 * Les deux pages prennent le format de la facture, et ses bandeaux : un
 * bon rendu sur A4 a plus de blanc, mais reste parfaitement lisible.
 */
export function genererFactureEtBonHTML(
  donnees: DonneesPiece,
  format: "a4" | "a5" = "a4",
  h: Habillage = NU,
  hBon: Habillage = h,
): string {
  const { page, contenu } = pieceEnPage(donnees, format, h);
  return documentHTML(h, {
    ...page,
    css: STYLES_BON_SORTIE,
    contenu: contenu
      + `<div style="break-before:page;page-break-before:always"></div>`
      + corpsBonSortie(donnees, hBon),
  });
}

// =====================================================================
//  Bon d'échange — A5, SANS AUCUN MONTANT
// =====================================================================

export interface ArticleEchange { article_nom: string; unite_libelle: string; quantite: number }

export interface DonneesEchange {
  numero_vente: string;
  date: string;
  client_nom: string;
  client_telephone?: string | null;
  /** Un article, ou plusieurs (retour groupé). */
  rendu: ArticleEchange | ArticleEchange[];
  remis: ArticleEchange | ArticleEchange[];
  societe: any;
  note?: string | null;
}

/**
 * Bon d'echange magasin.
 *
 * L'echange est le SEUL cas ou le magasinier doit faire deux gestes
 * opposes : reprendre une chose, en donner une autre. Sans papier il
 * n'a aucune instruction, et c'est la que naissent les ecarts de stock.
 *
 * Comme le bon de sortie : aucun montant. Le complement ou le reliquat
 * se regle a la caisse, pas au magasin — le magasinier n'a pas a savoir
 * qui doit quoi a qui.
 *
 * Les deux blocs sont volontairement DISSEMBLABLES : fleche vers le bas
 * pour ce qui rentre, vers le haut pour ce qui sort. Deux tableaux
 * identiques se confondent quand on travaille vite.
 */
export function genererBonEchangeHTML(
  d: DonneesEchange,
  // Un echange fait bouger de la marchandise : il prend l'habillage du
  // bon de livraison, comme le bon de sortie.
  h: Habillage = NU,
): string {
  const logoBase64 = h.logo;
  const q = (n: number) => (n % 1 === 0 ? n : n.toFixed(2));

  // Un bloc par sens, une ligne par article : le magasinier lit d'un
  // coup tout ce qui rentre, puis tout ce qui sort.
  const bloc = (
    titre: string, sens: string, couleur: string,
    a: ArticleEchange | ArticleEchange[],
  ) => `
    <div class="bloc" style="border-left:5px solid ${couleur}">
      <div class="bloc-t" style="color:${couleur}">${sens} ${titre}</div>
      ${(Array.isArray(a) ? a : [a]).map(x => `
        <div class="bloc-a">${esc(x.article_nom)}</div>
        <div class="bloc-q">${q(x.quantite)} <span>${esc(x.unite_libelle)}</span></div>`).join("")}
    </div>`;

  return `<!DOCTYPE html>
<html lang="fr">
<head>
  <meta charset="UTF-8">
  <title>Bon d'échange ${esc(d.numero_vente)}</title>
  <style>
    * { margin:0; padding:0; box-sizing:border-box; }
    body { font-family:Arial,sans-serif; font-size:12px; color:#000; }
    .page { padding:12mm; min-height:190mm; display:flex; flex-direction:column; }
    .entete { display:flex; justify-content:space-between;
              align-items:flex-start; border-bottom:2px solid #000;
              padding-bottom:8px; }
    .soc { font-size:15px; font-weight:bold; }
    .soc-det { font-size:10px; color:#555; }
    .titre { font-size:20px; font-weight:bold; letter-spacing:1px;
             text-align:right; line-height:1.1; }
    .ref { font-size:12px; text-align:right; margin-top:3px; }
    .client { margin:10px 0; padding:6px 8px; border:1px solid #bbb; }
    .lbl { font-size:9px; color:#777; text-transform:uppercase; }

    .bloc { padding:10px 12px; margin:10px 0; background:#f7f7f7; }
    .bloc-t { font-size:11px; font-weight:bold; text-transform:uppercase;
              letter-spacing:0.5px; margin-bottom:4px; }
    .bloc-a { font-size:15px; font-weight:bold; }
    /* La quantite est le seul chiffre du document. */
    .bloc-q { font-size:22px; font-weight:bold; margin-top:2px; }
    .bloc-q span { font-size:13px; font-weight:normal; color:#555; }

    .pied { margin-top:auto; padding-top:10px; }
    .signatures { display:flex; margin-top:14px; }
    .sig { flex:1; border:1px solid #999; padding:6px 8px 26px;
           margin-right:14px; }
    .sig:last-child { margin-right:0; }
    .sig .lbl { font-size:10px; color:#666; }
    .mention { margin-top:8px; font-size:10px; color:#666;
               border-top:1px solid #ddd; padding-top:6px; text-align:center; }
    @media print { body { margin:0; } @page { size:148mm 210mm; margin:0; } }
  </style>
</head>
<body>
  <div class="page">

    <div class="entete">
      <div>
        ${logoBase64
          ? `<img src="${esc(logoBase64)}" alt=""
                 style="max-height:42px;max-width:150px;object-fit:contain;display:block"/>`
          : ""}
        <div class="soc">${esc(d.societe.nom)}</div>
        ${d.societe.adresse ? `<div class="soc-det">${esc(d.societe.adresse)}</div>` : ""}
        ${d.societe.telephone ? `<div class="soc-det">Tél : ${esc(d.societe.telephone)}</div>` : ""}
      </div>
      <div>
        <div class="titre">BON D'ÉCHANGE</div>
        <div class="ref">
          Vente n° <strong>${esc(d.numero_vente)}</strong><br>
          <span style="font-size:11px;color:#555">${fmtDateHeure(d.date)}</span>
        </div>
      </div>
    </div>

    <div class="client">
      <div class="lbl">Client</div>
      <div style="font-weight:bold;font-size:13px">${esc(d.client_nom)}</div>
      ${d.client_telephone
        ? `<div style="font-size:11px;color:#555">${esc(d.client_telephone)}</div>` : ""}
    </div>

    ${bloc("le client rapporte", "&#8681;", "#b45309", d.rendu)}
    ${bloc("à lui remettre", "&#8679;", "#15803d", d.remis)}

    ${d.note
      ? `<div style="margin-top:6px;font-size:11px;font-style:italic;color:#555">
           ${esc(d.note)}</div>`
      : ""}

    <div class="pied">
      <div class="signatures">
        ${cadresSignature(h, ["Le magasinier (nom et signature)", "Le client (échange effectué)"], "sig", "lbl")}
      </div>
      <div class="mention">
        Ce bon ne porte aucun montant. Toute différence de prix se règle
        à la caisse, pas au magasin.
      </div>
    </div>

  </div>
  ${SCRIPT_IMPRESSION}
</body>
</html>`;
}
