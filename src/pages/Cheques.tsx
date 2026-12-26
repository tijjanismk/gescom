// pages/Cheques.tsx
//
// Un chèque est une promesse, pas de l'argent. Il n'entre pas dans le
// rapprochement de caisse — comme le mobile money, il n'est pas dans le
// tiroir.
//
// Cycle :  reçu → déposé → encaissé
//                     ↘ rejeté  (le paiement est annulé, la créance rouvre)

import { useState, useEffect, useCallback, useRef } from "react";
import { appeler as invoke } from "@/lib/pont";
import { message, confirm } from "@tauri-apps/plugin-dialog";
import {
  FileCheck, Loader2, RefreshCw, AlertTriangle, Clock,
  Landmark, CheckCircle2, XCircle,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { EchecLecture } from "@/components/EchecLecture";
import { CHEQUE_VIDE, ChampsCheque, chequeIncomplet } from "@/components/ChampsCheque";
import { creerTour } from "@/lib/reponse";
import { Card, CardContent } from "@/components/ui/card";

interface Cheque {
  id: string; numero: string; banque: string; tireur: string;
  montant: number; date_emission: string | null;
  date_echeance: string | null; statut: string;
  cree_le: string; client: string; jours_detention: number;
  /** D72 : repris par le client avec sa marchandise, pas refusé par la banque. */
  rendu_au_client?: boolean;
}

/** D72 : un règlement par chèque dont le numéro manque (vendeur sans le
 *  droit des chèques, réponse perdue). Vide dans le Gescom complet. */
interface SansNumero {
  paiement_id: string; vente_id: string; montant: number; cree_le: string; client: string; facture: string | null;
}

function ACompleter({ liste, onFait }: { liste: SansNumero[]; onFait: () => Promise<void> }) {
  const [choisi, setChoisi] = useState<string | null>(null);
  const [saisie, setSaisie] = useState(CHEQUE_VIDE);
  const [travail, setTravail] = useState(false);
  async function enregistrer(s: SansNumero) {
    setTravail(true);
    try {
      await invoke("enregistrer_cheque", {
        paiementId: s.paiement_id, venteId: s.vente_id, numero: saisie.numero.trim(), banque: saisie.banque.trim(),
        tireur: s.client, montant: s.montant, dateEmission: null, dateEcheance: null,
      });
      setChoisi(null);
      await onFait();
    } catch (e) {
      await message(`${e}`, { title: "Chèque non enregistré", kind: "error" });
    } finally { setTravail(false); }
  }
  return (
    <section aria-label="Chèques à compléter" className="mb-6 rounded-lg border border-l-4 border-amber-600">
      <div className="px-4 py-3">
        <h2 className="text-sm font-semibold">À compléter ({liste.length})</h2>
        <p className="text-xs text-muted-foreground">
          Payés par chèque, sans numéro ni banque. Tant qu'il manque, le chèque ne peut ni se déposer, ni se rendre.
        </p>
      </div>
      <div className="divide-y divide-border border-t border-border">
        {liste.map(s => (
          <div key={s.paiement_id} className="px-4 py-3 space-y-3">
            <div className="flex flex-wrap items-center gap-3">
              <p className="flex-1 min-w-[180px] text-sm">
                <span className="font-medium">{s.client}</span>
                <span className="text-xs text-muted-foreground">{s.facture && ` · ${s.facture}`} · {fmtDate(s.cree_le)}</span>
              </p>
              <p className="text-sm font-semibold tabular-nums">{fmt(s.montant)}</p>
              {choisi !== s.paiement_id && (
                <Button size="sm" variant="outline" onClick={() => { setChoisi(s.paiement_id); setSaisie(CHEQUE_VIDE); }}>
                  Ajouter le numéro
                </Button>
              )}
            </div>
            {choisi === s.paiement_id && (
              <form className="space-y-3 max-w-md" onSubmit={e => { e.preventDefault(); if (!chequeIncomplet(saisie) && !travail) enregistrer(s); }}>
                <ChampsCheque valeur={saisie} onChange={setSaisie} />
                <div className="flex gap-2">
                  <Button type="button" size="sm" variant="outline" onClick={() => setChoisi(null)}>Annuler</Button>
                  <Button type="submit" size="sm" disabled={travail || chequeIncomplet(saisie)}>Enregistrer le chèque</Button>
                </div>
              </form>
            )}
          </div>
        ))}
      </div>
    </section>
  );
}

function fmt(n: number): string {
  return new Intl.NumberFormat("fr-ML").format(n) + " F";
}
function fmtDate(iso: string | null): string {
  if (!iso) return "—";
  return new Date(iso).toLocaleDateString("fr-ML", {
    day: "2-digit", month: "2-digit", year: "numeric",
  });
}

const STATUTS = [
  { value: "tous",     label: "Tous" },
  { value: "recu",     label: "Reçus" },
  { value: "depose",   label: "Déposés" },
  { value: "encaisse", label: "Encaissés" },
  { value: "rejete",   label: "Rejetés" },
];

function Badge({ statut }: { statut: string }) {
  const style = {
    recu:     "bg-blue-100 text-blue-700",
    depose:   "bg-orange-100 text-orange-900",
    encaisse: "bg-green-100 text-green-700",
    rejete:   "bg-red-100 text-red-700",
  }[statut] ?? "bg-muted text-muted-foreground";
  const label = {
    recu: "Reçu", depose: "Déposé",
    encaisse: "Encaissé", rejete: "Rejeté", rendu: "Rendu au client",
  }[statut] ?? statut;
  return (
    <span className={`text-[10px] px-1.5 py-0.5 rounded font-medium ${style}`}>
      {label}
    </span>
  );
}

export function Cheques() {
  const [filtre, setFiltre] = useState("tous");
  // La liste lue, avec le filtre demandé : jamais celle d'un autre (H7).
  const [lu, setLu] = useState<{
    filtre: string; cheques: Cheque[]; total_en_attente: number; nb_dormants: number; a_completer?: SansNumero[];
  } | null>(null);
  const cheques = lu?.filtre === filtre ? lu.cheques : null;
  const dormants = lu?.nb_dormants ?? 0;
  const [erreur, setErreur] = useState<string | null>(null);
  const tour = useRef(creerTour()).current;

  const charger = useCallback(async () => {
    const estLaDerniere = tour();
    setErreur(null);
    try {
      const r = await invoke<{
        cheques: Cheque[]; total_en_attente: number; nb_dormants: number; a_completer?: SansNumero[];
      }>("lire_cheques", { statut: filtre });
      if (estLaDerniere()) setLu({ ...r, filtre });
    } catch (e) {
      console.error("Erreur chèques :", e);
      if (estLaDerniere()) { setLu(null); setErreur(String(e)); }
    }
  }, [filtre, tour]);

  useEffect(() => { charger(); }, [charger]);

  async function changer(ch: Cheque, statut: string) {
    // Le rejet fait disparaître de l'argent déjà compté : on prévient.
    if (statut === "rejete") {
      const ok = await confirm(
        `Rejeter le chèque n° ${ch.numero} de ${fmt(ch.montant)} ?\n\n` +
        `Le paiement sera annulé et la créance du client se rouvrira. ` +
        `C'est le seul cas où de l'argent déjà encaissé disparaît.`,
        { title: "Chèque rejeté", kind: "warning" },
      );
      if (!ok) return;
    }
    try {
      const r = await invoke<{ creance_rouverte: boolean; paiement_annule: boolean }>(
        "changer_statut_cheque", { chequeId: ch.id, statut, motif: null });
      if (r.creance_rouverte) {
        await message(
          `Créance rouverte pour ${ch.client}.\n` +
          `Le client apparaît de nouveau comme devant ${fmt(ch.montant)}.`,
          { title: "Créance rouverte", kind: "warning" });
      } else if (statut === "rejete") {
        await message(
          r.paiement_annule
            ? `Chèque rejeté : son paiement de ${fmt(ch.montant)} est annulé. ` +
              `La vente est annulée ou déclarée perdue, elle ne revient donc pas dans les créances. ` +
              `Si de l'argent a été rendu contre ce chèque, le réclamer à ${ch.client}.`
            : `Chèque rejeté. Aucune créance ne s'est rouverte : aucun paiement par chèque ` +
              `de ${fmt(ch.montant)} n'attend sur la vente. Vérifier les règlements de ${ch.client}.`,
          { title: "Chèque rejeté", kind: "warning" });
      }
      await charger();
    } catch (e) {
      await message(`${e}`, { title: "Erreur", kind: "error" });
    }
  }

  return (
    <div className="flex-1 overflow-auto p-6">

      <div className="flex flex-wrap items-center justify-between gap-3 mb-6">
        <div className="flex items-center gap-2">
          <FileCheck className="h-5 w-5" />
          <h1 className="text-2xl font-semibold">Chèques</h1>
        </div>
        <Button variant="outline" size="sm" onClick={charger}>
          <RefreshCw className="h-4 w-4 mr-2" /> Actualiser
        </Button>
      </div>

      {/* ── Indicateurs ── */}
      <div className="grid grid-cols-1 sm:grid-cols-2 gap-4 mb-6">
        <Card>
          <CardContent className="pt-4">
            <p className="text-xs text-muted-foreground flex items-center gap-1">
              <Landmark className="h-3 w-3" /> En attente d'encaissement
            </p>
            <p className="text-2xl font-bold mt-1">{lu ? fmt(lu.total_en_attente) : "—"}</p>
            <p className="text-xs text-muted-foreground mt-1">
              Cet argent n'est pas dans le tiroir et n'entre pas dans le
              rapprochement de caisse.
            </p>
          </CardContent>
        </Card>

        <Card className={dormants > 0 ? "border-orange-400" : ""}>
          <CardContent className="pt-4">
            <p className="text-xs text-muted-foreground flex items-center gap-1">
              <Clock className="h-3 w-3" /> Non déposés depuis 15 jours
            </p>
            <p className={`text-2xl font-bold mt-1 ${
              dormants > 0 ? "text-orange-800" : ""}`}>{lu ? dormants : "—"}</p>
            <p className="text-xs text-muted-foreground mt-1">
              Un chèque gardé trop longtemps perd sa valeur de recours.
            </p>
          </CardContent>
        </Card>
      </div>

      {(lu?.a_completer ?? []).length > 0 && <ACompleter liste={lu!.a_completer!} onFait={charger} />}

      {/* ── Filtres ── */}
      <div className="flex flex-wrap gap-2 mb-4">
        {STATUTS.map(s => (
          <button key={s.value} onClick={() => setFiltre(s.value)}
            className={`px-3 py-1.5 rounded-full text-xs font-medium border
              ${filtre === s.value
                ? "bg-foreground text-background border-foreground"
                : "border-border hover:bg-muted"}`}>
            {s.label}
          </button>
        ))}
      </div>

      {/* ── Liste ── */}
      {erreur ? (
        <EchecLecture quoi="Les chèques" erreur={erreur} onReessayer={charger} />
      ) : !cheques ? (
        <div className="flex justify-center py-8">
          <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
        </div>
      ) : cheques.length === 0 ? (
        <p className="text-sm text-muted-foreground py-8 text-center">
          Aucun chèque {filtre !== "tous" && "dans cet état"}.
        </p>
      ) : (
        <div className="border border-border rounded-lg divide-y divide-border">
          {cheques.map(ch => (
            <div key={ch.id}
              className="flex flex-wrap items-center gap-3 px-4 py-3 hover:bg-muted/30">
              <div className="flex-1 min-w-[180px]">
                <p className="text-sm font-medium flex items-center gap-2">
                  <span className="font-mono">n° {ch.numero}</span>
                  <Badge statut={ch.rendu_au_client ? "rendu" : ch.statut} />
                  {ch.statut === "recu" && ch.jours_detention > 15 && (
                    <span className="text-[10px] px-1.5 py-0.5 rounded
                                     bg-orange-100 text-orange-900
                                     flex items-center gap-1">
                      <AlertTriangle className="h-2.5 w-2.5" />
                      {ch.jours_detention} j
                    </span>
                  )}
                </p>
                <p className="text-xs text-muted-foreground">
                  {ch.banque}
                  {ch.tireur && ` · ${ch.tireur}`}
                  {ch.client !== "—" && ` · ${ch.client}`}
                  {ch.date_echeance && ` · échéance ${fmtDate(ch.date_echeance)}`}
                </p>
              </div>

              <div className="text-right min-w-[110px]">
                <p className="text-sm font-semibold">{fmt(ch.montant)}</p>
                <p className="text-xs text-muted-foreground">
                  reçu le {fmtDate(ch.cree_le)}
                </p>
              </div>

              <div className="flex gap-1">
                {ch.statut === "recu" && (
                  <Button variant="outline" size="sm"
                    onClick={() => changer(ch, "depose")}>
                    Déposer
                  </Button>
                )}
                {ch.statut === "depose" && (
                  <Button size="sm" onClick={() => changer(ch, "encaisse")}>
                    <CheckCircle2 className="h-3.5 w-3.5 mr-1" /> Encaissé
                  </Button>
                )}
                {(ch.statut === "recu" || ch.statut === "depose") && (
                  <Button variant="outline" size="sm"
                    onClick={() => changer(ch, "rejete")}
                    className="text-destructive border-destructive/30
                               hover:bg-destructive/10">
                    <XCircle className="h-3.5 w-3.5 mr-1" /> Rejeté
                  </Button>
                )}
              </div>
            </div>
          ))}
        </div>
      )}

      <p className="text-xs text-muted-foreground mt-4">
        Un chèque rejeté annule le paiement : la créance du client se
        rouvre et la facture repasse en « émis ».
      </p>
    </div>
  );
}
