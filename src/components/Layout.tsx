import { useState, useEffect, useMemo } from "react";
import { peut } from "@/lib/droits";
import { appeler as invoke, dossierCourant } from "@/lib/pont";
import {
  ShoppingCart, Package, Users, Wallet,
  BarChart3, Settings, Menu, X, Store,
  ShoppingBag, Truck, RotateCcw, LogOut,
  Lock, ChevronDown, FileText,
  MessageCircle, BarChart2, BookOpen, ArrowLeftRight, Warehouse,
  FileCheck, Network, Search, History,
} from "lucide-react";
import { cn } from "@/lib/utils";
import type { UtilisateurConnecte } from "@/pages/PageLogin";
import { PaletteCommandes } from "@/components/PaletteCommandes";
import type { ActionPalette } from "@/lib/palette";
import { ONGLETS_PARAMETRES } from "@/lib/onglets-parametres";
import { chargerMenu, estCache, surChangementMenu } from "@/lib/menu";
import { ONGLETS_RETIRES, poserEdition, useSimplifie } from "@/lib/edition";

// Chaque entree dit DE QUOI elle a besoin.
//
// C'etait deux listes figees, choisies par `role === "patron"`. Depuis
// que le commercant cree ses propres roles, un « magasinier » tombait
// dans la liste de l'employe — sans Transferts, qui est justement son
// travail.
//
// `droit` absent = visible par tous. Ce sont les ecrans qui ne font que
// LIRE : le noyau ne filtre pas les lectures, les cacher ici ne serait
// donc qu'un decor. Mieux vaut une regle vraie qu'une regle qui fait
// semblant.
// Exceptions depuis la v3 : les lectures que le SERVEUR refuse sans
// permission (C1) — l'Historique (`journal:lire`), le cahier du jour et
// les rapports (`rapports:lire`). Les montrer serait promettre un ecran
// qui repondra « refuse ».
const NAV = [
  { nom: "Tableau de bord", icone: BarChart3,      href: "dashboard"                                },
  { nom: "Ventes",          icone: ShoppingCart,   href: "ventes",       droit: "ventes:creer"       },
  { nom: "Achats",          icone: ShoppingBag,    href: "achats",       droit: "achats:creer"       },
  { nom: "Pièces",          icone: FileText,       href: "pieces",       droit: "pieces:creer"       },
  { nom: "Stock",           icone: Package,        href: "stock"                                    },
  { nom: "Clients",         icone: Users,          href: "clients",      droit: "clients:creer"      },
  { nom: "Fournisseurs",    icone: Truck,          href: "fournisseurs", droit: "achats:creer"       },
  { nom: "Caisse",          icone: Wallet,         href: "caisse",       droit: "caisse:mouvementer" },
  { nom: "Retours",         icone: RotateCcw,      href: "retours",      droit: "retours:creer"      },
  { nom: "Transferts",      icone: ArrowLeftRight, href: "transferts",   droit: "stock:transferer"   },
  { nom: "Chèques",         icone: FileCheck,      href: "cheques",      droit: "cheques:gerer"      },
  { nom: "Relances",        icone: MessageCircle,  href: "relances",     droit: "creances:gerer"     },
  { nom: "Journal",         icone: BookOpen,       href: "journal",      droit: "rapports:lire"      },
  { nom: "Historique",      icone: History,        href: "historique",   droit: "journal:lire"       },
  { nom: "Rapports",        icone: BarChart2,      href: "rapports",     droit: "rapports:lire"      },
  { nom: "Paramètres",      icone: Settings,       href: "parametres"                               },
];

interface Depot { id: string; nom: string; est_defaut?: boolean; }

interface LayoutProps {
  children: React.ReactNode;
  pageActive: string;
  onNaviguer: (page: string, params?: unknown) => void;
  /** null = vue consolidée, tous les dépôts. */
  depotActif: string | null;
  onChangerDepot: (id: string | null) => void;
  role: string;
  utilisateur: UtilisateurConnecte;
  onChangerMdp: () => void;
  onDeconnecter: () => void;
  /**
   * Horodatage du dernier evenement recu des autres postes.
   *
   * Sert a AFFICHER, pas a recharger : un rafraichissement automatique
   * ecraserait la saisie en cours du caissier. Le temoin dit « quelque
   * chose a bouge ailleurs », et c'est lui qui decide de rouvrir son
   * ecran.
   */
  activiteReseau?: number;
}

export function Layout({
  children, pageActive, onNaviguer, depotActif, onChangerDepot, role,
  utilisateur, onChangerMdp, onDeconnecter, activiteReseau = 0,
}: LayoutProps) {
  const [sidebarOuverte, setSidebarOuverte] = useState(true);
  const [activiteVue, setActiviteVue] = useState(0);

  // D37 : ce que le menu du dossier cache (Parametres → Menu). Un
  // affichage seulement ; relu a l'ouverture, redessine quand l'onglet
  // le change. Un echec de lecture laisse tout visible.
  const [revisionMenu, setRevisionMenu] = useState(0);
  useEffect(() => {
    // Un autre dossier peut avoir une autre édition : on repart du complet,
    // une lecture en échec n'enlève rien à personne.
    poserEdition(undefined);
    chargerMenu().catch(e => console.error("Menu :", e));
    return surChangementMenu(() => setRevisionMenu(n => n + 1));
  }, []);
  const simplifie = useSimplifie();
  const visible = (n: { href: string; droit?: string }) =>
    (!n.droit || peut(n.droit)) && !estCache(n.href);

  // Le temoin s'allume a la reception, puis s'eteint. Le laisser allume
  // en permanence le rendrait invisible au bout d'une heure.
  useEffect(() => {
    if (!activiteReseau || activiteReseau === activiteVue) return;
    setActiviteVue(activiteReseau);
    const t = setTimeout(() => setActiviteVue(0), 4000);
    return () => clearTimeout(t);
  }, [activiteReseau]);

  const [menuUtilisateur, setMenuUtilisateur] = useState(false);
  const [depots, setDepots] = useState<Depot[]>([]);

  // La palette de commandes : Ctrl+K partout, sur toutes les pages.
  // Les actions globales sont celles du menu (memes droits), les
  // onglets de Parametres, et le compte ; chaque ecran ajoute les
  // siennes tant qu'il est monte.
  const [paletteOuverte, setPaletteOuverte] = useState(false);
  useEffect(() => {
    function surTouche(e: KeyboardEvent) {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOuverte(o => !o);
      }
    }
    window.addEventListener("keydown", surTouche);
    return () => window.removeEventListener("keydown", surTouche);
  }, []);
  const actionsGlobales = useMemo<ActionPalette[]>(() => {
    const nav: ActionPalette[] = NAV
      .filter(visible)
      .map(n => ({
        id: `aller:${n.href}`, libelle: n.nom, groupe: "Aller à",
        detail: n.href === pageActive ? "page actuelle" : undefined,
        executer: () => onNaviguer(n.href),
      }));
    const parametres: ActionPalette[] = ONGLETS_PARAMETRES
      .filter(o => peut(o.droit) && !(simplifie && ONGLETS_RETIRES.includes(o.key)))
      .map(o => ({
        id: `parametres:${o.key}`, libelle: o.label, groupe: "Paramètres",
        detail: `Paramètres › ${o.label}`, motsCles: "parametres reglages",
        executer: () => onNaviguer("parametres", { onglet: o.key }),
      }));
    const compte: ActionPalette[] = [
      { id: "compte:mdp", libelle: "Changer mon mot de passe", groupe: "Compte", executer: onChangerMdp },
      { id: "compte:sortir", libelle: "Se déconnecter", groupe: "Compte", detail: utilisateur.nom,
        executer: onDeconnecter },
    ];
    return [...nav, ...parametres, ...compte];
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pageActive, utilisateur, revisionMenu, simplifie]);

  useEffect(() => {
    invoke<Depot[]>("lire_depots").then(liste => {
      setDepots(liste);
      // Le depot memorise dans localStorage peut avoir ete ferme depuis
      // — y compris par une version anterieure, qui ne remettait pas le
      // filtre a zero. Il reste alors selectionne sans figurer nulle
      // part : `lire_depots` ne renvoie que les actifs, donc le
      // selecteur ne le propose plus, et s'il ne reste qu'un depot
      // actif le selecteur disparait entierement (`multiDepot`).
      //
      // Pendant ce temps le tableau de bord continue de filtrer sur lui
      // et affiche zero partout — zero rupture, zero CA, zero creance —
      // sans qu'aucun ecran ne dise pourquoi, et sans moyen de revenir
      // en arriere. L'ecran Stock, lui, ne filtre pas par depot : d'ou
      // trois articles a regulariser d'un cote et zero rupture de
      // l'autre.
      //
      // On ne corrige que si la liste a bien ete lue : une liste vide
      // par erreur reseau ne doit pas effacer le choix de l'utilisateur.
      if (liste.length > 0 && depotActif
          && !liste.some(d => d.id === depotActif)) {
        onChangerDepot(null);
      }
    }).catch(console.error);
  }, []);

  // Le sélecteur n'a de sens qu'avec plusieurs dépôts. Avec un seul,
  // l'afficher ajouterait une décision inutile au quotidien.
  const multiDepot = depots.length > 1;

  const navigation = NAV.filter(visible);

  return (
    <div className="flex h-screen bg-background overflow-hidden">

      {/* Sidebar */}
      <aside className={cn(
        "flex flex-col bg-card border-r border-border transition-all duration-300",
        sidebarOuverte ? "w-56" : "w-14"
      )}>

        {/* En-tête */}
        <div className="flex items-center justify-between h-14 px-3 border-b border-border">
          {sidebarOuverte && (
            <div className="flex items-center gap-2">
              <Store className="h-5 w-5 text-primary" />
              <span className="font-semibold text-sm">Gescom</span>
              {/* Un autre poste vient d'ecrire. On le SIGNALE, on ne
                  recharge pas : le caissier est peut-etre en pleine
                  saisie. */}
              {activiteVue > 0 && (
                <span title="Un autre poste vient d'enregistrer une opération"
                  className="flex items-center gap-1 rounded-full bg-primary/10
                             px-1.5 py-0.5 text-[10px] text-primary">
                  <Network className="h-3 w-3" /> réseau
                </span>
              )}
            </div>
          )}
          <button
            onClick={() => setSidebarOuverte(!sidebarOuverte)}
            className="p-1.5 rounded-md hover:bg-accent transition-colors">
            {sidebarOuverte ? <X className="h-4 w-4" /> : <Menu className="h-4 w-4" />}
          </button>
        </div>

        {/* La palette : le bouton dit qu'elle existe, Ctrl+K la sort. */}
        <div className="px-2 pt-2">
          <button
            onClick={() => setPaletteOuverte(true)}
            title="Palette de commandes (Ctrl+K)"
            className={cn(
              "flex w-full items-center gap-2 rounded-md border border-border text-xs",
              "text-muted-foreground hover:bg-accent hover:text-accent-foreground transition-colors",
              sidebarOuverte ? "h-8 px-2" : "h-8 justify-center",
            )}>
            <Search className="h-3.5 w-3.5 shrink-0" />
            {sidebarOuverte && (
              <>
                <span className="flex-1 text-left truncate">Aller à… faire…</span>
                <kbd className="rounded border bg-muted px-1 text-[10px]">Ctrl K</kbd>
              </>
            )}
          </button>
        </div>

        {/* Magasin actif — masqué s'il n'y a qu'un seul magasin */}
        {multiDepot && sidebarOuverte && (
          <div className="px-2 pt-2">
            <label className="text-[10px] uppercase text-muted-foreground
                              px-1 mb-1 flex items-center gap-1">
              <Warehouse className="h-3 w-3" /> Magasin
            </label>
            <select
              value={depotActif ?? ""}
              onChange={e => onChangerDepot(e.target.value || null)}
              className="w-full h-8 text-xs border border-border rounded-md
                         bg-background px-2 focus:outline-none
                         focus:ring-1 focus:ring-primary">
              <option value="">Tous les magasins</option>
              {depots.map(d => (
                <option key={d.id} value={d.id}>{d.nom}</option>
              ))}
            </select>
          </div>
        )}

        {/* Navigation */}
        <nav className="flex-1 p-2 space-y-0.5 overflow-auto">
          {navigation.map(item => {
            const Icone = item.icone;
            const estActif = pageActive === item.href;
            return (
              <button key={item.href} onClick={() => onNaviguer(item.href)}
                className={cn(
                  "w-full flex items-center gap-3 px-2.5 py-2 rounded-md text-sm transition-colors",
                  estActif
                    ? "bg-primary text-primary-foreground"
                    : "text-muted-foreground hover:bg-accent hover:text-accent-foreground"
                )}>
                <Icone className="h-4 w-4 shrink-0" />
                {sidebarOuverte && <span className="truncate">{item.nom}</span>}
              </button>
            );
          })}
        </nav>

        {/* Pied — utilisateur */}
        <div className="border-t border-border">
          <div className="relative">
            <button
              onClick={() => setMenuUtilisateur(!menuUtilisateur)}
              className={cn(
                "w-full flex items-center gap-2 p-3 hover:bg-accent transition-colors",
                sidebarOuverte ? "justify-between" : "justify-center"
              )}>
              <div className="flex items-center gap-2 min-w-0">
                <div className="w-6 h-6 rounded-full bg-primary flex items-center justify-center shrink-0">
                  <span className="text-xs text-primary-foreground font-medium">
                    {utilisateur.nom[0].toUpperCase()}
                  </span>
                </div>
                {sidebarOuverte && (
                  <div className="min-w-0 text-left">
                    <p className="text-xs font-medium truncate">{utilisateur.nom}</p>
                    <p className="text-xs text-muted-foreground capitalize">{role}</p>
                    {/* v3 : le dossier ouvert par la session. Pour en
                        changer, on se déconnecte (plan, décision 3). */}
                    {dossierCourant()?.societe && (
                      <p className="text-[11px] text-muted-foreground truncate"
                        title="Dossier ouvert — pour en changer, se déconnecter">
                        {dossierCourant()!.societe}
                      </p>
                    )}
                  </div>
                )}
              </div>
              {sidebarOuverte && (
                <ChevronDown className={cn(
                  "h-3.5 w-3.5 text-muted-foreground transition-transform shrink-0",
                  menuUtilisateur && "rotate-180"
                )} />
              )}
            </button>

            {menuUtilisateur && (
              <div className={cn(
                "absolute bottom-full left-0 right-0 bg-card border border-border rounded-t-md shadow-md",
                !sidebarOuverte && "left-14 right-auto w-40"
              )}>
                <button
                  onClick={() => { setMenuUtilisateur(false); onChangerMdp(); }}
                  className="w-full flex items-center gap-2 px-3 py-2 text-sm
                             hover:bg-accent transition-colors">
                  <Lock className="h-3.5 w-3.5 text-muted-foreground" />
                  <span>Changer mot de passe</span>
                </button>
                <button
                  onClick={() => { setMenuUtilisateur(false); onDeconnecter(); }}
                  className="w-full flex items-center gap-2 px-3 py-2 text-sm
                             text-destructive hover:bg-accent transition-colors">
                  <LogOut className="h-3.5 w-3.5" />
                  <span>Se déconnecter</span>
                </button>
              </div>
            )}
          </div>
        </div>
      </aside>

      {/* Contenu */}
      <main className="flex-1 flex flex-col overflow-hidden"
        onClick={() => setMenuUtilisateur(false)}>
        {children}
      </main>
      <PaletteCommandes
        ouverte={paletteOuverte}
        onFermer={() => setPaletteOuverte(false)}
        globales={actionsGlobales}
        onNaviguer={onNaviguer}
      />
    </div>
  );
}
