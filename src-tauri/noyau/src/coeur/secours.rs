//! D73 : le code de secours du patron, et le mot de passe provisoire.
//!
//! Pur : la forme, la lecture d'un code tape a la main, le tirage. Rien
//! ici ne lit la base.

/// Trente-deux signes qui ne se confondent pas a l'ecriture : ni I, L, O,
/// ni U (lu V). Trente-deux : cinq bits par signe, sans biais.
const SIGNES: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Seize signes : quatre-vingts bits. Un code ne se devine pas, meme sans
/// compter les essais.
pub const LONGUEUR: usize = 16;

fn tirer(n: usize) -> String {
    // Le hasard du systeme, par `uuid` (comme les jetons de session). Les
    // octets 6 et 8 d'un v4 portent des bits fixes : on ne les prend pas.
    let mut s = String::with_capacity(n);
    while s.len() < n {
        let u = uuid::Uuid::new_v4();
        for (i, o) in u.as_bytes().iter().enumerate() {
            if i != 6 && i != 8 && s.len() < n {
                s.push(SIGNES[(o & 31) as usize] as char);
            }
        }
    }
    s
}

/// Un code neuf, en quatre groupes : `K7QF-3MRT-9XWD-2HPA`.
pub fn engendrer_code() -> String {
    grouper(&tirer(LONGUEUR))
}

/// Un mot de passe provisoire, court : il ne sert qu'une connexion.
pub fn engendrer_provisoire() -> String {
    tirer(8).to_ascii_lowercase()
}

fn grouper(code: &str) -> String {
    code.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-")
}

/// Le code tel qu'il se compare : tape en minuscules, avec ou sans tirets,
/// un O pour un zero, un I ou un L pour un un. `None` : ce n'est pas un code.
pub fn lire_code(tape: &str) -> Option<String> {
    let mut s = String::with_capacity(LONGUEUR);
    for c in tape.chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '–' | '—' | '.' | '_')) {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !c.is_ascii() || !SIGNES.contains(&(c as u8)) {
            return None;
        }
        s.push(c);
    }
    (s.len() == LONGUEUR).then_some(s)
}

/// Qui peut remettre le mot de passe de qui. Un compte qui gere les
/// utilisateurs sans tout pouvoir ne prend pas celui du patron : il
/// entrerait a sa place.
pub fn verifier_reinitialisation(
    soi_meme: bool,
    acteur_acces_total: bool,
    cible_acces_total: bool,
    cible_protegee: bool,
    nom: &str,
) -> Result<(), String> {
    if soi_meme {
        return Err("Pour votre propre mot de passe : « Changer le mot de passe », avec l'ancien.".to_string());
    }
    if cible_protegee {
        return Err(format!("« {nom} » est un compte protégé : son mot de passe ne se remet pas d'ici."));
    }
    if cible_acces_total && !acteur_acces_total {
        return Err(format!("« {nom} » a tous les droits : seul un compte qui les a aussi peut remettre son mot de passe."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_code_neuf_se_relit_comme_il_a_ete_ecrit() {
        let mut vus = std::collections::HashSet::new();
        for _ in 0..200 {
            let c = engendrer_code();
            assert_eq!(c.len(), 19, "{c}");
            assert_eq!(c.matches('-').count(), 3, "{c}");
            assert!(!c.contains(['I', 'L', 'O', 'U']), "{c}");
            assert_eq!(lire_code(&c).unwrap(), c.replace('-', ""));
            assert!(vus.insert(c));
        }
    }

    #[test]
    fn un_code_tape_a_la_main_se_comprend() {
        let bon = Some("K7QF3MRT9XWD2010".to_string());
        for tape in ["K7QF-3MRT-9XWD-2010", "k7qf3mrt9xwd2010", " k7qf 3mrt 9xwd 2oIo ", "K7QF—3MRT—9XWD—2OLO"] {
            assert_eq!(lire_code(tape), bon, "{tape}");
        }
        for faux in ["", "K7QF-3MRT-9XWD", "K7QF-3MRT-9XWD-20100", "K7QF-3MRT-9XWD-201U", "K7QF-3MRT-9XWD-201é"] {
            assert_eq!(lire_code(faux), None, "{faux}");
        }
    }

    #[test]
    fn un_mot_de_passe_provisoire_passe_les_regles() {
        for _ in 0..50 {
            crate::coeur::assistant::verifier_mot_de_passe(&engendrer_provisoire(), "awa").unwrap();
        }
    }

    #[test]
    fn un_gerant_ne_prend_pas_le_compte_du_patron() {
        assert!(verifier_reinitialisation(false, true, false, false, "Awa").is_ok());
        assert!(verifier_reinitialisation(false, false, false, false, "Awa").is_ok());
        assert!(verifier_reinitialisation(false, true, true, false, "Associé").is_ok());
        assert!(verifier_reinitialisation(false, false, true, false, "Patron").unwrap_err().contains("tous les droits"));
        assert!(verifier_reinitialisation(false, true, true, true, "Secours").unwrap_err().contains("protégé"));
        assert!(verifier_reinitialisation(true, true, true, false, "Patron").unwrap_err().contains("propre mot de passe"));
    }
}
