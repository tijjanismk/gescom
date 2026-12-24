-- La base telle que la version 2026-10-28 (b03ac85) la laissait chez le client :
-- son schema.sql, puis ses propres migrations (persistance/mod.rs, v2.rs).
-- Fige : ne pas le mettre a jour.

CREATE TABLE role (
    id          TEXT PRIMARY KEY,
    nom         TEXT NOT NULL UNIQUE,
    permissions TEXT NOT NULL DEFAULT '[]',
    cree_le     TEXT NOT NULL,
    modifie_le  TEXT NOT NULL,
    origine     TEXT NOT NULL DEFAULT 'app'
, acces_total INTEGER NOT NULL DEFAULT 0, protege INTEGER NOT NULL DEFAULT 0, remise_max_pct REAL, remboursement_max INTEGER, credit_max INTEGER, description TEXT);

CREATE TABLE utilisateur (
    id          TEXT PRIMARY KEY,
    nom         TEXT NOT NULL,
    role_id     TEXT NOT NULL REFERENCES role(id),
    actif       INTEGER NOT NULL DEFAULT 1,
    cree_le     TEXT NOT NULL,
    modifie_le  TEXT NOT NULL,
    origine     TEXT NOT NULL DEFAULT 'app'
);

CREATE TABLE utilisateur_auth (
    utilisateur_id      TEXT NOT NULL PRIMARY KEY REFERENCES utilisateur(id),
    pseudo              TEXT UNIQUE,
    email               TEXT UNIQUE,
    mot_de_passe        TEXT NOT NULL,
    doit_changer_mdp    INTEGER NOT NULL DEFAULT 0,
    derniere_connexion  TEXT
);

CREATE TABLE config_app (
    cle     TEXT PRIMARY KEY,
    valeur  TEXT NOT NULL
);

CREATE TABLE parametres_societe (
    id              INTEGER PRIMARY KEY DEFAULT 1,
    nom             TEXT NOT NULL DEFAULT 'Ma Société',
    adresse         TEXT,
    telephone       TEXT,
    telephone2      TEXT,
    email           TEXT,
    nif             TEXT,
    rccm            TEXT,
    site_web        TEXT,
    logo_chemin     TEXT,
    entete_chemin   TEXT,
    pied_chemin     TEXT,
    pied_facture    TEXT DEFAULT 'Merci de votre confiance',
    devise          TEXT NOT NULL DEFAULT 'FCFA',
    -- CURRENT_TIMESTAMP et non datetime('now') : meme valeur pour
    -- SQLite, et PostgreSQL le comprend.
    modifie_le      TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CHECK (id = 1)
);

CREATE TABLE categorie (
    id                  TEXT PRIMARY KEY,
    nom                 TEXT NOT NULL UNIQUE,
    schema_attributs    TEXT NOT NULL DEFAULT '[]',
    actif               INTEGER NOT NULL DEFAULT 1,
    cree_le             TEXT NOT NULL,
    modifie_le          TEXT NOT NULL,
    origine             TEXT NOT NULL DEFAULT 'app'
);

CREATE TABLE article (
    id                  TEXT PRIMARY KEY,
    nom                 TEXT NOT NULL,
    categorie_id        TEXT REFERENCES categorie(id),
    unite_base          TEXT NOT NULL DEFAULT 'unite',
    gere_en_stock       INTEGER NOT NULL DEFAULT 1,
    dernier_prix_achat  INTEGER,
    code_barre          TEXT UNIQUE,
    attributs           TEXT NOT NULL DEFAULT '{}',
    actif               INTEGER NOT NULL DEFAULT 1,
    cree_le             TEXT NOT NULL,
    modifie_le          TEXT NOT NULL,
    cree_par            TEXT NOT NULL DEFAULT 'system',
    modifie_par         TEXT NOT NULL DEFAULT 'system',
    origine             TEXT NOT NULL DEFAULT 'app'
, taux_tva_defaut REAL NOT NULL DEFAULT 0.0);

CREATE TABLE unite_vente (
    id              TEXT PRIMARY KEY,
    article_id      TEXT NOT NULL REFERENCES article(id),
    libelle         TEXT NOT NULL,
    facteur         REAL NOT NULL DEFAULT 1.0,
    prix_reference  INTEGER NOT NULL DEFAULT 0,
    actif           INTEGER NOT NULL DEFAULT 1,
    cree_le         TEXT NOT NULL,
    modifie_le      TEXT NOT NULL,
    cree_par        TEXT NOT NULL DEFAULT 'system',
    modifie_par     TEXT NOT NULL DEFAULT 'system',
    origine         TEXT NOT NULL DEFAULT 'app',
    -- D45 : le carton a son propre EAN. Unique avec article.code_barre,
    -- controle par le code (ajouter_unite_vente).
    code_barre      TEXT
);

CREATE TABLE depot (
    id          TEXT PRIMARY KEY,
    nom         TEXT NOT NULL,
    est_defaut  INTEGER NOT NULL DEFAULT 0,
    actif       INTEGER NOT NULL DEFAULT 1,
    cree_le     TEXT NOT NULL,
    modifie_le  TEXT NOT NULL,
    origine     TEXT NOT NULL DEFAULT 'app'
);

CREATE TABLE stock_depot (
    id          TEXT PRIMARY KEY,
    article_id  TEXT NOT NULL REFERENCES article(id),
    depot_id    TEXT NOT NULL REFERENCES depot(id),
    quantite    REAL NOT NULL DEFAULT 0,
    UNIQUE(article_id, depot_id)
);

CREATE TABLE client (
    id              TEXT PRIMARY KEY,
    code            TEXT NOT NULL UNIQUE,
    nom             TEXT NOT NULL,
    telephone       TEXT,
    adresse         TEXT,
    nif             TEXT,
    email           TEXT,
    est_generique   INTEGER NOT NULL DEFAULT 0,
    actif           INTEGER NOT NULL DEFAULT 1,
    cree_le         TEXT NOT NULL,
    modifie_le      TEXT NOT NULL,
    cree_par        TEXT NOT NULL DEFAULT 'system',
    modifie_par     TEXT NOT NULL DEFAULT 'system',
    origine         TEXT NOT NULL DEFAULT 'app',
    -- PLAN-EQUIPE H-2 (D34) : pas de second fichier clients — un
    -- prospect EST un client, `statut` = 'prospect' | 'client'. Il
    -- redevient 'client' tout seul a sa premiere vente
    -- (argent::creer_vente_datee_sur). `origine_prospect` dit d'ou il
    -- vient (salon, recommandation, passage...) — distincte d'`origine`
    -- ci-dessus, qui dit d'ou vient la LIGNE de donnees (app/demo/import).
    statut          TEXT NOT NULL DEFAULT 'client',
    origine_prospect TEXT
);

CREATE TABLE fournisseur (
    id          TEXT PRIMARY KEY,
    nom         TEXT NOT NULL,
    telephone   TEXT,
    nif         TEXT,
    adresse     TEXT,
    email       TEXT,
    est_voisin  INTEGER NOT NULL DEFAULT 0,
    actif       INTEGER NOT NULL DEFAULT 1,
    cree_le     TEXT NOT NULL,
    modifie_le  TEXT NOT NULL,
    origine     TEXT NOT NULL DEFAULT 'app',
    -- « Fournisseur divers » (coeur::tiers::FOURNISSEUR_DIVERS) : les
    -- achats faits sans nommer de fournisseur, payes comptant. Un par
    -- dossier, cree a la premiere occasion (achats::fournisseur_divers*).
    est_generique INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE vente (
    id              TEXT PRIMARY KEY,
    client_id       TEXT NOT NULL REFERENCES client(id),
    depot_id        TEXT NOT NULL REFERENCES depot(id),
    mode_reglement  TEXT NOT NULL DEFAULT 'credit',
    auteur_id       TEXT,
    statut          TEXT NOT NULL DEFAULT 'creance_ouverte',
    date_vente      TEXT NOT NULL,
    cree_le         TEXT NOT NULL,
    modifie_le      TEXT NOT NULL,
    cree_par        TEXT NOT NULL DEFAULT 'system',
    modifie_par     TEXT NOT NULL DEFAULT 'system',
    origine         TEXT NOT NULL DEFAULT 'app'
, piece_id TEXT);

CREATE TABLE ligne_vente (
    id                          TEXT PRIMARY KEY,
    vente_id                    TEXT NOT NULL REFERENCES vente(id),
    article_id                  TEXT NOT NULL REFERENCES article(id),
    unite_vente_id              TEXT NOT NULL REFERENCES unite_vente(id),
    depot_source_id             TEXT NOT NULL REFERENCES depot(id),
    source_approvisionnement    TEXT NOT NULL DEFAULT 'stock',
    vente_a_decouvert           INTEGER NOT NULL DEFAULT 0,
    quantite                    REAL NOT NULL,
    prix_reference              INTEGER NOT NULL,
    prix_pratique               INTEGER NOT NULL,
    taux_tva                    REAL NOT NULL DEFAULT 0.0,
    montant_tva                 INTEGER NOT NULL DEFAULT 0,
    cree_le                     TEXT NOT NULL,
    origine                     TEXT NOT NULL DEFAULT 'app'
);

CREATE TABLE facture (
    id              TEXT PRIMARY KEY,
    numero          TEXT NOT NULL UNIQUE,
    vente_id        TEXT NOT NULL REFERENCES vente(id),
    statut          TEXT NOT NULL DEFAULT 'validee',
    total           INTEGER NOT NULL DEFAULT 0,
    date_validation TEXT,
    cree_le         TEXT NOT NULL,
    modifie_le      TEXT NOT NULL,
    cree_par        TEXT NOT NULL DEFAULT 'system',
    modifie_par     TEXT NOT NULL DEFAULT 'system',
    origine         TEXT NOT NULL DEFAULT 'app'
);

CREATE TABLE paiement (
    id              TEXT PRIMARY KEY,
    vente_id        TEXT NOT NULL REFERENCES vente(id),
    montant         INTEGER NOT NULL,
    mode            TEXT NOT NULL DEFAULT 'especes',
    date_paiement   TEXT NOT NULL,
    auteur_id       TEXT,
    cree_le         TEXT NOT NULL,
    cree_par        TEXT NOT NULL DEFAULT 'system',
    origine         TEXT NOT NULL DEFAULT 'app',
    annule_paiement_id TEXT
);

CREATE TABLE piece_commerciale (
    id               TEXT PRIMARY KEY,
    type_piece       TEXT NOT NULL,
    numero           TEXT NOT NULL UNIQUE,
    statut           TEXT NOT NULL DEFAULT 'brouillon',
    tiers_type       TEXT NOT NULL DEFAULT 'client',
    tiers_id         TEXT NOT NULL,
    depot_id         TEXT REFERENCES depot(id),
    piece_origine_id TEXT REFERENCES piece_commerciale(id),
    auteur_id        TEXT,
    date_piece       TEXT NOT NULL,
    date_echeance    TEXT,
    remise_globale   REAL NOT NULL DEFAULT 0,
    note             TEXT,
    -- La reference du TIERS : le numero que le fournisseur a mis sur sa
    -- propre facture. Le notre (`numero`) est a nous et ne dit rien au
    -- fournisseur quand on l'appelle pour contester une ligne.
    reference        TEXT,
    cree_le          TEXT NOT NULL,
    modifie_le       TEXT NOT NULL,
    origine          TEXT NOT NULL DEFAULT 'app',
    -- D35 : le nom du tiers tel qu'il etait ecrit a l'emission. Pose
    -- au premier renommage du client (passage::figer_noms) ou du
    -- fournisseur (fournisseurs::figer_noms, lot D.9) ; NULL tant que la
    -- fiche n'a pas change de nom — on lit alors la fiche.
    tiers_nom        TEXT,
    -- Lot D.10 : le code du client tel qu'il etait ecrit a l'emission.
    -- Pose quand une fiche de passage est rattachee a un client
    -- (passage::rattacher_sur) : sa facture garde son PAS-…
    tiers_code       TEXT
);

CREATE TABLE ligne_piece (
    id               TEXT PRIMARY KEY,
    piece_id         TEXT NOT NULL REFERENCES piece_commerciale(id),
    article_id       TEXT NOT NULL REFERENCES article(id),
    unite_vente_id   TEXT NOT NULL REFERENCES unite_vente(id),
    quantite         REAL NOT NULL,
    prix_unitaire    INTEGER NOT NULL,
    remise_pct       REAL NOT NULL DEFAULT 0,
    remise_montant   INTEGER NOT NULL DEFAULT 0,
    taux_tva         REAL NOT NULL DEFAULT 0,
    montant_tva      INTEGER NOT NULL DEFAULT 0,
    montant_ht       INTEGER NOT NULL,
    cree_le          TEXT NOT NULL
, quantite_livree REAL NOT NULL DEFAULT 0);

CREATE TABLE session_caisse (
    id                  TEXT PRIMARY KEY,
    statut              TEXT NOT NULL DEFAULT 'ouverte',
    fond_ouverture      INTEGER NOT NULL DEFAULT 0,
    solde_theorique     INTEGER,
    especes_comptees    INTEGER,
    ecart               INTEGER,
    ouvert_par          TEXT,
    ferme_le            TEXT,
    cree_le             TEXT NOT NULL,
    modifie_le          TEXT NOT NULL,
    origine             TEXT NOT NULL DEFAULT 'app'
, poste_id TEXT, utilisateur_id TEXT);

CREATE TABLE mouvement_caisse (
    id              TEXT PRIMARY KEY,
    session_id      TEXT NOT NULL REFERENCES session_caisse(id),
    sens            TEXT NOT NULL,
    moyen           TEXT NOT NULL DEFAULT 'especes',
    montant         INTEGER NOT NULL,
    motif           TEXT NOT NULL DEFAULT 'autre',
    operation_id    TEXT,
    -- Dépenses : motif porte la catégorie technique ('depense'),
    -- libelle le texte saisi, categorie le poste comptable.
    libelle         TEXT,
    categorie       TEXT,
    date_mouvement  TEXT NOT NULL,
    cree_le         TEXT NOT NULL,
    cree_par        TEXT,
    origine         TEXT NOT NULL DEFAULT 'app'
, poste_id TEXT);

CREATE TABLE mouvement_stock (
    id              TEXT PRIMARY KEY,
    article_id      TEXT NOT NULL REFERENCES article(id),
    depot_id        TEXT NOT NULL REFERENCES depot(id),
    type_mouvement  TEXT NOT NULL,
    quantite_delta  REAL NOT NULL,
    motif           TEXT,
    operation_id    TEXT,
    auteur_id       TEXT,
    date_mouvement  TEXT NOT NULL,
    cree_le         TEXT NOT NULL,
    cree_par        TEXT,
    origine         TEXT NOT NULL DEFAULT 'app'
, fournisseur_id TEXT, prix_achat_unitaire INTEGER);

CREATE TABLE transfert (
    id              TEXT PRIMARY KEY,
    bon             TEXT,
    article_id      TEXT NOT NULL REFERENCES article(id),
    depot_source    TEXT NOT NULL REFERENCES depot(id),
    depot_dest      TEXT NOT NULL REFERENCES depot(id),
    quantite        REAL NOT NULL,
    unite_vente_id  TEXT,
    motif           TEXT,
    auteur_id       TEXT,
    date_transfert  TEXT NOT NULL,
    cree_le         TEXT NOT NULL,
    origine         TEXT NOT NULL DEFAULT 'app'
);

CREATE TABLE retour (
    id                      TEXT PRIMARY KEY,
    vente_id                TEXT NOT NULL REFERENCES vente(id),
    -- La ligne exacte retournee. NULL sur les retours anterieurs a
    -- v1.3, qui ne se rattachaient qu'a l'article.
    ligne_vente_id          TEXT REFERENCES ligne_vente(id),
    article_id              TEXT NOT NULL REFERENCES article(id),
    unite_vente_id          TEXT NOT NULL REFERENCES unite_vente(id),
    quantite                REAL NOT NULL,
    depot_reintegration_id  TEXT NOT NULL REFERENCES depot(id),
    mode_resolution         TEXT NOT NULL,
    montant_credit          INTEGER NOT NULL,
    reliquat                INTEGER NOT NULL DEFAULT 0,
    reliquat_resolution     TEXT,
    auteur_id               TEXT,
    date_retour             TEXT NOT NULL,
    cree_le                 TEXT NOT NULL,
    cree_par                TEXT NOT NULL DEFAULT 'system',
    origine                 TEXT NOT NULL DEFAULT 'app'
);

CREATE TABLE avoir (
    id                      TEXT PRIMARY KEY,
    client_id               TEXT NOT NULL REFERENCES client(id),
    retour_id               TEXT REFERENCES retour(id),
    -- Piece AVC d'origine (bug #8) : sans ce lien, un avoir deja
    -- consomme continuait d'afficher son montant plein en « reste »
    -- dans l'ecran Pieces. Sur les bases deja amorcees, la meme
    -- colonne arrive par une migration (persistance/mod.rs) : l'ALTER
    -- y echoue en silence des qu'elle est deja la, comme le reste des
    -- colonnes ajoutees apres coup.
    piece_id                TEXT,
    montant                 INTEGER NOT NULL,
    statut                  TEXT NOT NULL DEFAULT 'ouvert',
    vente_utilisation_id    TEXT REFERENCES vente(id),
    cree_le                 TEXT NOT NULL,
    origine                 TEXT NOT NULL DEFAULT 'app'
);

CREATE TABLE paiement_fournisseur (
            id              TEXT PRIMARY KEY,
            fournisseur_id  TEXT NOT NULL,
            montant         INTEGER NOT NULL,
            mode            TEXT NOT NULL DEFAULT 'especes',
            note            TEXT,
            auteur_id       TEXT,
            date_paiement   TEXT NOT NULL,
            cree_le         TEXT NOT NULL,
            origine         TEXT NOT NULL DEFAULT 'app'
        , piece_id TEXT, annule_paiement_id TEXT);

CREATE TABLE creance_irrecouvrable (
            id          TEXT PRIMARY KEY,
            vente_id    TEXT NOT NULL,
            motif       TEXT NOT NULL,
            auteur_id   TEXT,
            date_marque TEXT NOT NULL,
            cree_le     TEXT NOT NULL,
            origine     TEXT NOT NULL DEFAULT 'app'
        );

CREATE TABLE relance_creance (
            id           TEXT PRIMARY KEY,
            vente_id     TEXT NOT NULL,
            canal        TEXT NOT NULL DEFAULT 'whatsapp',
            note         TEXT,
            auteur_id    TEXT,
            date_relance TEXT NOT NULL,
            cree_le      TEXT NOT NULL,
            origine      TEXT NOT NULL DEFAULT 'app'
        );

CREATE TABLE journal (
    id              TEXT PRIMARY KEY,
    type_evenement  TEXT NOT NULL,
    entite_type     TEXT NOT NULL,
    entite_id       TEXT NOT NULL,
    auteur_id       TEXT,
    ancien_valeur   TEXT,
    nouveau_valeur  TEXT,
    origine         TEXT NOT NULL DEFAULT 'app',
    date_evenement  TEXT NOT NULL,
    annule_paiement_id TEXT
);

CREATE TABLE utilisateur_plafond (
    utilisateur_id      TEXT PRIMARY KEY REFERENCES utilisateur(id),
    remise_max_pct      REAL,
    remboursement_max   INTEGER,
    credit_max          INTEGER,
    modifie_le          TEXT NOT NULL,
    modifie_par         TEXT
);

CREATE TABLE compte_comptable (
    numero      TEXT NOT NULL,
    dossier_id  TEXT NOT NULL DEFAULT '',
    libelle     TEXT NOT NULL,
    classe      INTEGER NOT NULL,
    parent      TEXT,
    origine     TEXT NOT NULL DEFAULT 'syscohada',
    cree_le     TEXT NOT NULL,
    PRIMARY KEY (numero, dossier_id)
);

CREATE TABLE affectation_comptable (
    dossier_id  TEXT NOT NULL,
    operation   TEXT NOT NULL,
    compte      TEXT NOT NULL,
    modifie_le  TEXT NOT NULL,
    modifie_par TEXT,
    PRIMARY KEY (dossier_id, operation)
);

CREATE TABLE employe (
    id               TEXT PRIMARY KEY,
    dossier_id       TEXT NOT NULL,
    nom              TEXT NOT NULL,
    fonction         TEXT NOT NULL,
    telephone        TEXT,
    date_entree      TEXT,
    piece_identite   TEXT,
    contrat_ecrit    INTEGER NOT NULL DEFAULT 0,
    contrat_date     TEXT,
    declare          INTEGER NOT NULL DEFAULT 0,
    numero_inps      TEXT,
    salaire_mensuel  INTEGER,
    tarif_journalier INTEGER,
    commission_pct   REAL,
    a_la_tache       INTEGER NOT NULL DEFAULT 0,
    -- G-1 : le plafond de ses avances en cours ; vide = pas de plafond.
    avance_max       INTEGER,
    utilisateur_id   TEXT REFERENCES utilisateur(id),
    depot_id         TEXT,
    statut           TEXT NOT NULL DEFAULT 'actif',
    date_depart      TEXT,
    motif_depart     TEXT,
    note             TEXT,
    cree_le          TEXT NOT NULL,
    modifie_le       TEXT NOT NULL
);

CREATE TABLE presence (
    id          TEXT PRIMARY KEY,
    dossier_id  TEXT NOT NULL,
    employe_id  TEXT NOT NULL REFERENCES employe(id),
    jour        TEXT NOT NULL,
    etat        TEXT NOT NULL,
    saisi_par   TEXT,
    saisi_le    TEXT NOT NULL,
    UNIQUE (employe_id, jour)
);

CREATE TABLE avance (
    id                   TEXT PRIMARY KEY,
    dossier_id           TEXT NOT NULL,
    employe_id           TEXT NOT NULL REFERENCES employe(id),
    montant              INTEGER NOT NULL,
    retenu               INTEGER NOT NULL DEFAULT 0,
    moyen                TEXT NOT NULL,
    motif                TEXT,
    date_avance          TEXT NOT NULL,
    statut               TEXT NOT NULL DEFAULT 'ouverte',
    mouvement_caisse_id  TEXT,
    cree_par             TEXT,
    cree_le              TEXT NOT NULL,
    annule_le            TEXT,
    -- Revue du 28/10 (point 6, D32) : une avance nee d'un trop-verse,
    -- creee a la validation d'une rectificative ; la fiche qui l'a dit
    -- (moyen `trop_verse`, rien ne sort de la tresorerie).
    trop_verse_fiche_id  TEXT,
    -- D42 : ce qu'une paie en retient au plus (l'accord passe avec
    -- l'employe) ; vide = tout sur la prochaine paie.
    mensualite           INTEGER
);

CREATE TABLE fiche_paie (
    id           TEXT PRIMARY KEY,
    dossier_id   TEXT NOT NULL,
    employe_id   TEXT NOT NULL REFERENCES employe(id),
    nom          TEXT NOT NULL,
    fonction     TEXT NOT NULL,
    du           TEXT NOT NULL,
    au           TEXT NOT NULL,
    prorata      INTEGER NOT NULL DEFAULT 0,
    statut       TEXT NOT NULL DEFAULT 'brouillon',
    numero       TEXT,
    brut         INTEGER NOT NULL DEFAULT 0,
    retenues     INTEGER NOT NULL DEFAULT 0,
    net          INTEGER NOT NULL DEFAULT 0,
    reporte      INTEGER NOT NULL DEFAULT 0,
    rectifie_id  TEXT,
    cree_par     TEXT,
    cree_le      TEXT NOT NULL,
    modifie_le   TEXT NOT NULL,
    valide_par   TEXT,
    valide_le    TEXT,
    -- Revue du 28/10 (point 4, D31) : ce qui a servi au calcul (salaire,
    -- tarif, taux de commission, compte, declaration, cotisations), en
    -- JSON, fige a la validation ; une rectificative le reprend. Vide
    -- sur une fiche d'avant : elle se relit sur ses lignes.
    conditions   TEXT
);

CREATE TABLE ligne_paie (
    id          TEXT PRIMARY KEY,
    dossier_id  TEXT NOT NULL,
    fiche_id    TEXT NOT NULL REFERENCES fiche_paie(id),
    rang        INTEGER NOT NULL,
    genre       TEXT NOT NULL,
    libelle     TEXT NOT NULL,
    quantite    REAL,
    prix        INTEGER,
    montant     INTEGER NOT NULL,
    source      TEXT,
    saisie      INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE versement_paie (
    id                   TEXT PRIMARY KEY,
    dossier_id           TEXT NOT NULL,
    fiche_id             TEXT NOT NULL REFERENCES fiche_paie(id),
    montant              INTEGER NOT NULL,
    moyen                TEXT NOT NULL,
    date_versement       TEXT NOT NULL,
    mouvement_caisse_id  TEXT,
    cree_par             TEXT,
    cree_le              TEXT NOT NULL
);

CREATE TABLE cotisation (
    id          TEXT PRIMARY KEY,
    dossier_id  TEXT NOT NULL,
    libelle     TEXT NOT NULL,
    qui         TEXT NOT NULL,
    taux        REAL NOT NULL,
    plafond     INTEGER,
    compte      TEXT,
    rang        INTEGER NOT NULL DEFAULT 0,
    cree_le     TEXT NOT NULL,
    modifie_le  TEXT NOT NULL
);

CREATE TABLE echange (
    id            TEXT PRIMARY KEY,
    dossier_id    TEXT NOT NULL,
    client_id     TEXT NOT NULL REFERENCES client(id),
    genre         TEXT NOT NULL,
    quoi          TEXT NOT NULL,
    suite_prevue  TEXT,
    auteur_id     TEXT,
    date_echange  TEXT NOT NULL,
    cree_le       TEXT NOT NULL
);

CREATE TABLE rappel (
    id                   TEXT PRIMARY KEY,
    dossier_id           TEXT NOT NULL,
    client_id            TEXT NOT NULL REFERENCES client(id),
    pour_utilisateur_id  TEXT NOT NULL,
    quand                TEXT NOT NULL,
    quoi                 TEXT NOT NULL,
    fait                 INTEGER NOT NULL DEFAULT 0,
    fait_le              TEXT,
    cree_par             TEXT,
    cree_le              TEXT NOT NULL
);

CREATE TABLE utilisateur_dossier (
    utilisateur_id  TEXT NOT NULL REFERENCES utilisateur(id),
    dossier_id      TEXT NOT NULL,
    role_id         TEXT NOT NULL REFERENCES role(id),
    cree_le         TEXT NOT NULL,
    cree_par        TEXT,
    PRIMARY KEY (utilisateur_id, dossier_id)
);

CREATE TABLE anomalie_vue (
    journal_id  TEXT PRIMARY KEY,
    vue_par     TEXT NOT NULL,
    vue_le      TEXT NOT NULL
);

CREATE TABLE impression (
    id           TEXT PRIMARY KEY,
    dossier_id   TEXT NOT NULL,
    objet_type   TEXT NOT NULL,
    objet_id     TEXT NOT NULL,
    rang         INTEGER NOT NULL,
    original     INTEGER NOT NULL DEFAULT 0,
    imprime_le   TEXT NOT NULL,
    auteur_id    TEXT,
    poste_id     TEXT
);

CREATE TABLE cheque_recu (
    id            TEXT PRIMARY KEY,
    paiement_id   TEXT,
    vente_id      TEXT,
    numero        TEXT NOT NULL,
    banque        TEXT NOT NULL,
    tireur        TEXT,
    montant       INTEGER NOT NULL,
    date_emission TEXT,
    date_echeance TEXT,
    statut        TEXT NOT NULL DEFAULT 'recu',
    motif_rejet   TEXT,
    cree_le       TEXT NOT NULL,
    modifie_le    TEXT NOT NULL,
    origine       TEXT NOT NULL DEFAULT 'app'
);

CREATE TABLE poste (
            id              TEXT PRIMARY KEY,
            nom             TEXT NOT NULL,
            empreinte       TEXT NOT NULL UNIQUE,
            genre           TEXT NOT NULL DEFAULT 'caisse',
            actif           INTEGER NOT NULL DEFAULT 1,
            dernier_contact TEXT,
            derniere_ip     TEXT,
            cree_le         TEXT NOT NULL,
            modifie_le      TEXT NOT NULL
         );

CREATE TABLE session_reseau (
            id              TEXT PRIMARY KEY,
            jeton_hash      TEXT NOT NULL UNIQUE,
            poste_id        TEXT NOT NULL REFERENCES poste(id),
            utilisateur_id  TEXT NOT NULL REFERENCES utilisateur(id),
            ouvert_le       TEXT NOT NULL,
            expire_le       TEXT NOT NULL,
            revoque_le      TEXT,
            revoque_par     TEXT,
            derniere_vue    TEXT
         , dossier_id TEXT, derniere_commande TEXT);

CREATE TABLE compteur_piece (
            cle     TEXT PRIMARY KEY,
            dernier INTEGER NOT NULL
         );

CREATE TABLE utilisateur_permission (
            utilisateur_id TEXT NOT NULL REFERENCES utilisateur(id),
            permission     TEXT NOT NULL,
            accorde        INTEGER NOT NULL DEFAULT 1,
            cree_le        TEXT NOT NULL,
            cree_par       TEXT,
            PRIMARY KEY (utilisateur_id, permission)
         );

CREATE TABLE dossier (
            id                TEXT PRIMARY KEY,
            code              TEXT NOT NULL UNIQUE,
            societe           TEXT NOT NULL,
            clos              INTEGER NOT NULL DEFAULT 0,
            cree_le           TEXT NOT NULL,
            modifie_le        TEXT NOT NULL
         );

CREATE TABLE exercice (
            id                TEXT PRIMARY KEY,
            dossier_id        TEXT NOT NULL,
            date_debut        TEXT NOT NULL,
            date_fin          TEXT NOT NULL,
            prolonge_jusqu_au TEXT,
            clos              INTEGER NOT NULL DEFAULT 0,
            cree_le           TEXT NOT NULL,
            modifie_le        TEXT NOT NULL
         );

CREATE INDEX idx_transfert_bon ON transfert(bon);

CREATE INDEX idx_facture_numero      ON facture(numero);

CREATE INDEX idx_facture_vente        ON facture(vente_id);

CREATE INDEX idx_journal_entite       ON journal(entite_type, entite_id);

CREATE INDEX idx_journal_date         ON journal(date_evenement);

CREATE INDEX idx_ligne_piece ON ligne_piece(piece_id);

CREATE INDEX idx_ligne_vente_vente    ON ligne_vente(vente_id);

CREATE INDEX idx_mouvement_caisse     ON mouvement_caisse(session_id);

CREATE INDEX idx_mouvement_stock      ON mouvement_stock(article_id);

CREATE INDEX idx_paiement_vente       ON paiement(vente_id);

CREATE INDEX idx_piece_tiers ON piece_commerciale(tiers_id, tiers_type);

CREATE INDEX idx_piece_type ON piece_commerciale(type_piece);

CREATE INDEX idx_stock_depot_article  ON stock_depot(article_id, depot_id);

CREATE INDEX idx_vente_client         ON vente(client_id);

CREATE INDEX idx_vente_date           ON vente(date_vente DESC);

CREATE INDEX idx_vente_statut         ON vente(statut);

CREATE INDEX idx_echange_client       ON echange(client_id);

CREATE INDEX idx_rappel_client        ON rappel(client_id);

CREATE INDEX idx_rappel_pour          ON rappel(pour_utilisateur_id, fait);

CREATE INDEX idx_relance_vente        ON relance_creance(vente_id);

CREATE INDEX idx_impression_objet     ON impression(objet_type, objet_id);

CREATE INDEX idx_cheque_statut ON cheque_recu(statut);

CREATE INDEX idx_cheque_vente  ON cheque_recu(vente_id);

CREATE INDEX idx_avoir_piece ON avoir(piece_id);

CREATE INDEX idx_unite_code_barre
            ON unite_vente(code_barre);

CREATE INDEX idx_retour_ligne ON retour(ligne_vente_id);

CREATE INDEX idx_poste_empreinte ON poste(empreinte);

CREATE INDEX idx_session_reseau_jeton
             ON session_reseau(jeton_hash);

CREATE INDEX idx_session_reseau_actives
             ON session_reseau(revoque_le, expire_le);

CREATE UNIQUE INDEX idx_caisse_ouverte_par_utilisateur
         ON session_caisse(utilisateur_id)
         WHERE statut = 'ouverte' AND utilisateur_id IS NOT NULL;

CREATE INDEX idx_mouvement_stock_article_depot
         ON mouvement_stock(article_id, depot_id);

CREATE TRIGGER stock_suit_les_mouvements
         AFTER INSERT ON mouvement_stock
         BEGIN
           INSERT INTO stock_depot (id, article_id, depot_id, quantite)
           VALUES (lower(hex(randomblob(16))), NEW.article_id, NEW.depot_id,
                   NEW.quantite_delta)
           ON CONFLICT(article_id, depot_id)
           DO UPDATE SET quantite = quantite + NEW.quantite_delta;
         END;
