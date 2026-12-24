//! Lire un nombre ecrit a la main dans un fichier CSV (revue du
//! 20/11/2026, F2 et F3).
//!
//! La regle : ce qui peut se lire de deux facons se REFUSE. L'ancienne
//! lecture ne gardait que les chiffres : « 600,00 » devenait 60 000 F et
//! « -500 » devenait 500, ecrits sur l'article sans un mot.
//!
//! Une cellule vide n'est pas une valeur : `None`, et l'article garde ce
//! qu'il a.

use super::saisie::MONTANT_MAX;

/// Espace, espace insecable, espace fine insecable (ce qu'Excel met entre
/// les milliers).
fn est_un_espace(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}' | '\u{202f}')
}

/// « 1 250 000 » ou « 1.250.000 » : des groupes de trois chiffres, avec
/// UN separateur. « 6 50 », « 12.50 » ou « 1 250.000 » : `None`.
fn milliers(v: &str) -> Option<String> {
    if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) {
        return Some(v.to_string());
    }
    for separe in [est_un_espace as fn(char) -> bool, |c| c == '.'] {
        let groupes: Vec<&str> = v.split(separe).collect();
        let chiffres = groupes.iter().all(|g| !g.is_empty() && g.chars().all(|c| c.is_ascii_digit()));
        if groupes.len() > 1 && chiffres && groupes[0].len() <= 3 && groupes[1..].iter().all(|g| g.len() == 3) {
            return Some(groupes.concat());
        }
    }
    None
}

/// Un montant en francs. Vide : `None`.
///
/// Se lisent : « 12500 », « 12 500 », « 12.500 », « 12500 F », et
/// « 600,00 » — des centimes nuls, ecrits par un tableur, ne laissent
/// aucun doute. « 12,500 » se refuse : douze mille cinq cents pour un
/// tableur anglais, douze et demi pour un francais.
pub fn lire_montant(brut: &str) -> Result<Option<i64>, String> {
    let v = brut.trim_matches(|c: char| c.is_whitespace() || est_un_espace(c));
    if v.is_empty() {
        return Ok(None);
    }
    if v.starts_with(['-', '+']) {
        return Err("un montant s'écrit sans signe".to_string());
    }
    let sans_monnaie = {
        let bas = v.to_lowercase();
        let reste = ["f cfa", "fcfa", "xof", "f"].iter().find_map(|m| bas.strip_suffix(m).map(str::to_string));
        reste.unwrap_or(bas)
    };
    let nombre = sans_monnaie.trim_end_matches(|c: char| c.is_whitespace() || est_un_espace(c));
    let entier = [",00", ",0", ".00", ".0"].iter().find_map(|z| nombre.strip_suffix(z)).unwrap_or(nombre);
    let Some(chiffres) = milliers(entier) else {
        return Err("montant illisible : écrire des francs entiers, 12500 ou 12 500".to_string());
    };
    match chiffres.parse::<i64>() {
        Ok(n) if n <= MONTANT_MAX => Ok(Some(n)),
        _ => Err("montant trop grand : vérifier le nombre de zéros".to_string()),
    }
}

/// Une quantite, un facteur, un seuil : la virgule ou le point est la
/// decimale (l'export ecrit « 2.5 », Excel « 2,5 »). Jamais negatif. Vide :
/// `None`.
pub fn lire_decimal(brut: &str) -> Result<Option<f64>, String> {
    let v: String = brut.trim().replace(',', ".");
    if v.is_empty() {
        return Ok(None);
    }
    if v.starts_with('-') {
        return Err("un nombre négatif n'a pas de sens ici".to_string());
    }
    let (entier, decimales) = v.split_once('.').unwrap_or((&v, "0"));
    let lisible = milliers(entier).filter(|_| !decimales.is_empty() && decimales.chars().all(|c| c.is_ascii_digit()));
    lisible
        .and_then(|e| format!("{e}.{decimales}").parse::<f64>().ok())
        .map(Some)
        .ok_or_else(|| "nombre illisible : écrire 12 ou 2,5".to_string())
}

/// Combien d'unites de base contient l'unite de la ligne. Zero n'en est
/// pas un.
pub fn lire_facteur(brut: &str) -> Result<Option<f64>, String> {
    match lire_decimal(brut)? {
        Some(f) if f <= 0.0 => Err("le facteur est plus grand que zéro".to_string()),
        f => Ok(f),
    }
}

/// La colonne « TVA % » : « 18 », « 18% », ou « 0,18 ». A partir de 1,
/// c'est un pourcentage — « 1 » est un pour cent, pas cent pour cent.
/// Rend le taux (0,18).
pub fn lire_taux(brut: &str) -> Result<Option<f64>, String> {
    let v = brut.trim();
    let v = v.strip_suffix('%').unwrap_or(v);
    match lire_decimal(v)? {
        Some(t) if t > 100.0 => Err("une TVA va de 0 à 100 %".to_string()),
        Some(t) if t >= 1.0 => Ok(Some(t / 100.0)),
        t => Ok(t),
    }
}

/// L'unite d'un article EXISTANT que vise une ligne.
#[derive(Debug, Clone, PartialEq)]
pub enum Unite {
    /// Elle existe sous ce libelle ; son facteur ne change que si la ligne
    /// en donne un.
    Connue { libelle: String, facteur: Option<f64> },
    /// Elle s'ajoute, avec le facteur que la ligne donne.
    Nouvelle { libelle: String, facteur: f64 },
}

/// Quelle unite la ligne met a jour, d'apres celles de l'article
/// (`connues`) et son unite de base.
///
/// Sans unite ecrite, c'est l'unite de base : en creer une nommee
/// « unité » donnait deux prix a l'article. Une unite nouvelle exige son
/// facteur : le supposer egal a 1 ne sortait du stock qu'un kilo par sac.
pub fn viser_unite(connues: &[String], base: &str, demandee: &str, facteur: Option<f64>) -> Result<Unite, String> {
    let voulue = if demandee.is_empty() { base } else { demandee };
    let meme = |a: &str| a.trim().to_lowercase() == voulue.trim().to_lowercase();
    if let Some(l) = connues.iter().find(|l| meme(l)) {
        return Ok(Unite::Connue { libelle: l.clone(), facteur });
    }
    match (demandee.is_empty(), connues, facteur) {
        // Une seule unite : pas de doute sur celle que vise la ligne.
        (true, [seule], _) => Ok(Unite::Connue { libelle: seule.clone(), facteur }),
        (true, _, _) => Err("dire l'unité : l'article en a plusieurs".to_string()),
        (false, _, Some(f)) => Ok(Unite::Nouvelle { libelle: demandee.to_string(), facteur: f }),
        (false, _, None) => Err(format!(
            "l'article n'a pas d'unité « {demandee} ». Pour l'ajouter, dire dans la colonne Facteur combien de \
             « {base} » elle contient"
        )),
    }
}

/// Sans ligne de titres, l'ordre v1.3 : huit colonnes au plus. Au-dela,
/// c'est un export dont les titres ont ete effaces : son `Facteur`
/// decalerait tout (le facteur lu comme prix, le prix d'achat comme TVA).
pub const COLONNES_SANS_TITRES: usize = 8;

/// Combien de colonnes une ligne remplit : les points-virgules qu'Excel
/// laisse au bout ne comptent pas.
pub fn colonnes_remplies(champs: &[String]) -> usize {
    champs.iter().rposition(|c| !c.is_empty()).map_or(0, |i| i + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_montant_qui_n_a_qu_une_lecture_se_lit() {
        for (brut, lu) in [
            ("12500", 12_500),
            (" 12 500 ", 12_500),
            ("12.500", 12_500),
            ("1\u{202f}250\u{a0}000", 1_250_000),
            ("1.250.000", 1_250_000),
            ("600,00", 600),
            ("600.00", 600),
            ("12 500,00", 12_500),
            ("12500 F", 12_500),
            ("12 500 FCFA", 12_500),
            ("0", 0),
        ] {
            assert_eq!(lire_montant(brut), Ok(Some(lu)), "{brut}");
        }
        assert_eq!(lire_montant("  "), Ok(None));
    }

    #[test]
    fn un_montant_ambigu_se_refuse() {
        for brut in
            ["-500", "+500", "12,500", "12,5", "12.50", "6 50", "1 2500", "1250 000", "1 250.000", "1.5e3", "abc", "F", ",00", "12500 USD", "1000000001"]
        {
            assert!(lire_montant(brut).is_err(), "{brut} : {:?}", lire_montant(brut));
        }
    }

    #[test]
    fn un_nombre_decimal_ne_prend_ni_signe_ni_mot() {
        for (brut, lu) in [("2,5", 2.5), ("2.5", 2.5), ("1.125", 1.125), ("40", 40.0), ("1 200,5", 1200.5)] {
            assert_eq!(lire_decimal(brut), Ok(Some(lu)), "{brut}");
        }
        for brut in ["-1", "NaN", "inf", "1e5", "2,", ",5", "1,2,3", "douze"] {
            assert!(lire_decimal(brut).is_err(), "{brut}");
        }
        assert_eq!(lire_decimal(""), Ok(None));
        assert!(lire_facteur("0").is_err());
    }

    #[test]
    fn une_tva_est_un_pourcentage() {
        for (brut, lu) in [("18", 0.18), ("18%", 0.18), ("18 %", 0.18), ("0,18", 0.18), ("1", 0.01), ("0", 0.0), ("100", 1.0)] {
            assert_eq!(lire_taux(brut), Ok(Some(lu)), "{brut}");
        }
        assert!(lire_taux("650").is_err());
        assert_eq!(lire_taux(""), Ok(None));
    }

    #[test]
    fn l_unite_visee_ne_se_devine_pas() {
        let riz = vec!["kg".to_string(), "Sac".to_string()];
        let connue = |l: &str, f| Ok(Unite::Connue { libelle: l.to_string(), facteur: f });
        assert_eq!(viser_unite(&riz, "kg", "sac", None), connue("Sac", None));
        assert_eq!(viser_unite(&riz, "kg", "Sac", Some(25.0)), connue("Sac", Some(25.0)));
        assert_eq!(viser_unite(&riz, "kg", "", None), connue("kg", None));
        assert_eq!(viser_unite(&["Boite".to_string()], "unité", "", None), connue("Boite", None));
        assert!(viser_unite(&riz, "unité", "", None).is_err());
        assert!(viser_unite(&riz, "kg", "Palette", None).unwrap_err().contains("« kg »"));
        assert_eq!(
            viser_unite(&riz, "kg", "Palette", Some(1000.0)),
            Ok(Unite::Nouvelle { libelle: "Palette".to_string(), facteur: 1000.0 })
        );
    }

    #[test]
    fn les_points_virgules_du_bout_ne_comptent_pas() {
        let c = |t: &str| colonnes_remplies(&t.split(';').map(str::to_string).collect::<Vec<_>>());
        assert_eq!(c("Mil;Cereales;Sac;9000;7000;0;;5;;;"), 8);
        assert_eq!(c("Riz;Cereales;Sac;50;30000;500;18;;0"), 9);
        assert_eq!(c(";;"), 0);
    }
}
