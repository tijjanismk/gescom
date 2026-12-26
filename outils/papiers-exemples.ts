// outils/papiers-exemples.ts — un exemple de CHAQUE papier fabriqué par
// l'écran, pour outils/verifier-papiers.mjs (lot 6, D65).
//
// Un générateur exporté par src/lib/generer*.ts et absent d'ici fait
// échouer la vérification : un papier nouveau s'ajoute dans EXEMPLES.

import * as pdf from "@/lib/genererPDF";
import * as recu from "@/lib/genererRecu";
import * as releve from "@/lib/genererReleve";
import * as bulletin from "@/lib/genererBulletin";
import * as etatPaie from "@/lib/genererEtatPaie";
import * as manuel from "@/lib/genererManuel";
import * as journal from "@/lib/genererJournal";
import * as rapports from "@/lib/genererRapports";
import * as stock from "@/lib/genererStock";
import * as transfert from "@/lib/genererTransfert";
import * as etiquettes from "@/lib/genererEtiquettes";
export { esc, mention } from "@/lib/impression";

/** Les modules dont chaque générateur doit avoir son exemple. */
export const MODULES: Record<string, Record<string, unknown>> = {
  genererPDF: pdf, genererRecu: recu, genererReleve: releve, genererBulletin: bulletin,
  genererEtatPaie: etatPaie, genererManuel: manuel, genererJournal: journal,
  genererRapports: rapports, genererStock: stock, genererTransfert: transfert,
  genererEtiquettes: etiquettes,
};

const D = "2026-12-24T10:15:00";
const IMG = "data:image/png;base64,AAAA";

const societe = {
  nom: "Quincaillerie Awa", adresse: "Bamako", telephone: "70 00 00 00", telephone2: "76 00 00 00",
  email: "a@b.ml", site_web: "awa.ml", nif: "NIF1", rccm: "RC1", devise: "FCFA",
};
const reglage = {
  format: "a4", colonnes: ["reference", "remise", "tva"], recap_tva: true, montant_lettres: true, mention: null,
  signatures: [{ libelle: "Pour acquit", image: IMG }, { libelle: "Le client", image: null }],
};
const habillages: Record<string, any> = {
  nu: {},
  texte: {
    logo: IMG, reglage, coordonnees: ["adresse", "telephone", "telephone2", "email", "site_web", "nif", "rccm"],
    filigrane: { texte: "AWA", image: null, opacite: 10, flou: 1, taille: 60 }, duplicata: { originalLe: D },
  },
  images: { logo: IMG, entete: IMG, pied: IMG, reglage, filigrane: { image: IMG, texte: null, opacite: 10, flou: 1, taille: 60 } },
};

const ligne = {
  article_nom: "Ciment", article_reference: "CIM", unite_libelle: "sac", quantite: 2, prix_unitaire: 5000,
  remise_pct: 10, taux_tva: 0.18, montant_ht: 9000, montant_tva: 1620,
};
const piece = {
  piece: {
    type_piece: "facture", numero: "FAC-1", reference: "BC-9", date_piece: D, date_echeance: D, remise_globale: 5,
    tiers_type: "client", client_nom: "Sté A", client_code: "C1", client_telephone: "70", client_adresse: "Kati",
    client_nif: "N9", note: "Livrer lundi", colonnes: ["reference", "remise", "tva"],
  },
  lignes: [ligne, { ...ligne, quantite: 1.5, remise_pct: 0 }],
  societe,
  totaux: {
    total_ht: 18000, remise_montant: 900, total_tva: 3240, total_net: 17100, total_ttc: 20340, encaisse: 1000,
    total_paye: 1500, eteint_par_retour: 300, regle_par_avoir: 200, reste_du: 18840,
    par_taux: [{ taux: 0.18, montant_ht: 17100, montant_tva: 3240 }],
  },
};
/** Gescom simplifié (D72) : une facture rendue le dit sur son papier. */
const remboursee = {
  ...piece, totaux: { ...piece.totaux, reste_du: 0, retour: { rendue: 20340, echangee: 0, argent: 10340, cheque: 10000, tout: true } },
};
const sansColonnes = { ...piece, piece: { ...piece.piece, type_piece: "bon_livraison", colonnes: [] } };
const article = { article_nom: "Ciment", unite_libelle: "sac", quantite: 1.5 };
const montants = {
  brut: 60000, avances: 5000, prets: 1000, retenues: 500, cotisations: 2000, charges: 3000, net: 51500, verse: 50000,
  reste: 1500, trop_verse: 100,
};
const mouvement = {
  date: D, type: "vente", libelle: "Vente", article: "Ciment", unite_base: "kg", quantite: 2.5, entrant: false,
  depot: "Magasin", motif: "casse", auteur: "Fanta", fournisseur: "Grossiste", prix_achat: 1, numero_facture: "FAC-1",
};
const parTranche = { montant: 1000, nb: 2 };

type Exemple = { generateur: string; donnees: any; faire: (d: any, h: any) => string; nu?: boolean };

/** `nu` : ce papier ne prend pas d'habillage. */
export const EXEMPLES: Exemple[] = [
  { generateur: "genererPieceHTML", donnees: piece, faire: (d, h) => pdf.genererPieceHTML(d, "a4", h) },
  { generateur: "genererPieceHTML", donnees: remboursee, faire: (d, h) => pdf.genererPieceHTML(d, "a4", h) },
  { generateur: "genererImpression", donnees: remboursee, faire: (d, h) => pdf.genererImpression(d, "thermique_80", h) },
  { generateur: "genererPieceHTML", donnees: sansColonnes, faire: (d, h) => pdf.genererPieceHTML(d, "a5", h) },
  { generateur: "genererImpression", donnees: piece, faire: (d, h) => pdf.genererImpression(d, "thermique_58", h) },
  { generateur: "genererTicketThermique", donnees: piece, faire: (d, h) => pdf.genererTicketThermique(d, h, 80) },
  { generateur: "genererBonSortieHTML", donnees: piece, faire: (d, h) => pdf.genererBonSortieHTML(d, h) },
  { generateur: "genererFactureEtBonHTML", donnees: piece, faire: (d, h) => pdf.genererFactureEtBonHTML(d, "a4", h, h) },
  {
    generateur: "genererBonEchangeHTML",
    donnees: { numero_vente: "FAC-1", date: D, client_nom: "Awa", client_telephone: "70", rendu: [article], remis: article, societe, note: "Vite" },
    faire: (d, h) => pdf.genererBonEchangeHTML(d, h),
  },
  ...(["client", "fournisseur"] as const).flatMap((cote): Exemple[] => [
    {
      generateur: "genererRecuHTML",
      donnees: { cote, montant: 5000, mode: "virement", date: D, note: "Solde", auteur: "Fanta", reference: "FAC-1", reste_du: 100, tiers: { nom: "Awa", code: "C1", telephone: "70", adresse: "Kati" }, societe },
      faire: (d, h) => recu.genererRecuHTML(d, h),
    },
    {
      generateur: "genererReleveHTML",
      donnees: { tiers: { nom: "Awa", code: "C1", telephone: "70", adresse: "Kati" }, lignes: [{ date: D, numero: "FAC-1", type: "Facture", total: 10, rendu: 1, paye: 2, reste: 7 }], total_du: 7, avoirs: 1, net_du: 6, societe },
      faire: (d, h) => releve.genererReleveHTML(d, cote, h),
    },
    {
      generateur: "genererReleveGlobalHTML",
      donnees: { lignes: [{ nom: "Awa", code: "C1", telephone: "70", nb: 2, total_du: 7 }], total_general: 7, societe },
      faire: (d, h) => releve.genererReleveGlobalHTML(d, cote, h),
    },
    {
      generateur: "genererHistoriqueReglementsHTML",
      donnees: { tiers: { nom: "Awa", code: "C1", telephone: "70" }, criteres: "moyen : espèces", societe, lignes: [{ date_paiement: D, numero_facture: "FAC-1", mode: "virement", montant: 5, reste_apres: 2, auteur_nom: "Fanta", est_annulation: false, deja_annule: true }, { date_paiement: D, numero_facture: "", mode: "retour", montant: 5, reste_apres: null, auteur_nom: "Fanta", est_annulation: true, deja_annule: false }] },
      faire: (d, h) => releve.genererHistoriqueReglementsHTML(d.tiers, cote, d.lignes, d.criteres, 7, d.societe, h),
    },
  ]),
  {
    generateur: "genererBulletinHTML",
    donnees: {
      id: "x", numero: "PAIE-1", statut: "remplacee", nom: "Awa", fonction: "vendeuse", du: "2026-12-01", au: "2026-12-31", brut: 60000,
      retenues: 5000, net: 55000, reporte: 100, verse: 50000, reste: 5000, trop_verse: 100, rectifie_numero: "PAIE-0", remplacee_par: "PAIE-2",
      valide_le: D, societe, personne: { telephone: "70", date_entree: "2020-01-01", declare: true, numero_inps: "I1" },
      lignes: [{ genre: "salaire", libelle: "Salaire", montant: 60000 }, { genre: "avance", libelle: "Avance", montant: -5000 }, { genre: "charge_patronale", libelle: "INPS", montant: 3000 }],
      versements: [{ montant: 50000, moyen: "troc", date: D }],
    },
    faire: (d, h) => bulletin.genererBulletinHTML(d, h),
  },
  {
    generateur: "genererEtatPaieHTML",
    donnees: {
      mois: "2026-12", du: "2026-12-01", au: "2026-12-31", lignes: [{ ...montants, employe_id: "e", nom: "Awa", fonction: "vendeuse", numeros: ["PAIE-1"] }],
      total: montants, cout: 63000, brouillons: [{ id: "b", employe_id: "e", nom: "Ali", fonction: "livreur", du: "2026-12-01", au: "2026-12-31", net: 1 }],
      sans_fiche: [{ employe_id: "f", nom: "Issa", fonction: "gardien" }], etabli_le: D, etabli_par: "Fanta", societe,
    },
    faire: (d, h) => etatPaie.genererEtatPaieHTML(d, h),
  },
  { generateur: "genererManuelHTML", nu: true, donnees: { nom: "Awa", logo: IMG }, faire: d => manuel.genererManuelHTML(d, d.logo) },
  {
    generateur: "genererJournalHTML", nu: true,
    donnees: {
      date: "2026-12-24", anomalies: [],
      ventes: [{ date: D, client: "Awa", description: "Ciment", unite: "sac", prix_unitaire: 1, quantite: 2, montant_ttc: 2, montant_ht: 2, mode: "credit", numero: "FAC-1" }],
      hors_jour: [{ client: "Awa", montant: 1, mode: "troc", date: D, date_vente: D, type: "solde" }],
      impayes: [{ client: "Awa", date_vente: D, total: 9, rendu: 1, paye: 2, reste: 6 }],
      achats: [{ fournisseur: "Grossiste", description: "Ciment", quantite: 2, prix_unitaire: 1, montant: 2, date: D }],
      retours: [{ sens: "client", tiers: "Awa", description: "Ciment", quantite: 1, prix_unitaire: 1, montant: 1, date: D }],
      mouvements: [{ type: "ajustement", libelle: "Ajustement", description: "Ciment", quantite: 1, entrant: true, motif: "inventaire", depot: "Magasin", auteur: "Fanta", date: D }],
      decouverts: [{ article: "Ciment", unite_base: "kg", quantite: 1, client: "Awa" }],
      depenses: [{ libelle: "Taxi", categorie: "divers", moyen: "troc", montant: 1, date: D }],
      depenses_par_categorie: [], caisse_par_moyen: [{ moyen: "troc", entrees: 3, sorties: 1 }],
      totaux: { ca_jour: 1, ca_jour_ht: 1, encaisse_jour: 1, ventes_jour: 1, retours_jour: 1, hors_jour: 1, impayes: 1, achats: 1, depenses: 1, reglement_fournisseur: 1, nb_ventes: 1 },
    },
    faire: d => journal.genererJournalHTML(d),
  },
  { generateur: "genererRapportCAHTML", nu: true, donnees: [{ mois: "2026-12", ca: 9, nb_ventes: 1, encaisse: 2, creances: 7, salaires: 1, apres_salaires: 8 }], faire: d => rapports.genererRapportCAHTML(d, true) },
  { generateur: "genererRapportClientsHTML", nu: true, donnees: { l: [{ id: "c", code: "C1", nom: "Awa", telephone: "70", ca: 9, nb_ventes: 1, creances: 2 }], du: "2026-12-01", au: "2026-12-31" }, faire: d => rapports.genererRapportClientsHTML(d.l, d.du, d.au) },
  { generateur: "genererRapportArticlesHTML", nu: true, donnees: { l: [{ id: "a", nom: "Ciment", unite: "sac", ca: 9, qte_vendue: 1.5, nb_ventes: 1, marge: 2 }], du: "2026-12-01", au: "2026-12-31" }, faire: d => rapports.genererRapportArticlesHTML(d.l, d.du, d.au) },
  { generateur: "genererRapportStockHTML", nu: true, donnees: [{ nom: "Ciment", unite: "sac", quantite: 1.5, prix_achat: 1, valeur_stock: 2, depot: "Magasin", statut: "alerte", en_negatif: true }], faire: d => rapports.genererRapportStockHTML(d) },
  { generateur: "genererRapportCreancesHTML", nu: true, donnees: { moins_30j: parTranche, tranche_30_60: parTranche, tranche_60_90: parTranche, plus_90j: parTranche }, faire: d => rapports.genererRapportCreancesHTML(d) },
  { generateur: "genererRapportTVAHTML", nu: true, donnees: { t: { par_taux: [{ taux: 0.18, total_tva: 1, total_ht: 9, nb_ventes: 1, tva_retours: 1, nb_retours: 1 }], total_tva: 1, tva_retours: 1 }, du: "2026-12-01", au: "2026-12-31" }, faire: d => rapports.genererRapportTVAHTML(d.t, true, d.du, d.au) },
  { generateur: "genererEtatStockHTML", nu: true, donnees: { societe, nb_articles: 1, nb_negatifs: 1, valeur_totale: 9, lignes: [{ categorie: "Bâtiment", article: "Ciment", depot: "Magasin", quantite: 1.5, unite: "sac", valeur: 9 }] }, faire: d => stock.genererEtatStockHTML(d) },
  { generateur: "genererMouvementsHTML", nu: true, donnees: { l: [mouvement, { ...mouvement, motif: "", entrant: true }], f: { type: "vente", recherche: "cim", debut: "2026-12-01", fin: "2026-12-31", groupe: true } }, faire: d => stock.genererMouvementsHTML(d.l, d.f) },
  { generateur: "genererBonTransfertHTML", nu: true, donnees: { bon: "TRF-1", date: D, depot_source: "Magasin", depot_dest: "Annexe", motif: "Réassort", auteur: "Fanta", societe, lignes: [{ article: "Ciment", unite: "sac", quantite: 1.5 }] }, faire: d => transfert.genererBonTransfertHTML(d) },
  { generateur: "genererEtiquettesHTML", nu: true, donnees: [{ nom: "Ciment", code_barre: "2000000000015", prix: 5 }, { nom: "Sucre", code_barre: "ABC-1", prix: 5 }], faire: d => etiquettes.genererEtiquettesHTML(d) },
];

export { habillages };
