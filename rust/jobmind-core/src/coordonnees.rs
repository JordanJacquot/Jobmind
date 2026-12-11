//! Les coordonnées retirées du CV avant de l'envoyer à Claude (choix de Jordan, 11/12/2026) : le téléphone, l'adresse
//! mail et l'adresse postale ne servent pas à écrire la lettre (la signature n'a besoin que du nom). Le reste du CV
//! est gardé mot pour mot : les passages que Claude cite pour prouver une phrase sont cherchés dans ce même texte.
//!
//! Ce qui est retiré :
//! - les numéros de téléphone français (« 06 12 34 56 78 », « 06.12.34.56.78 », « +33 6 12 34 56 78 ») ;
//! - les adresses mail ;
//! - une ligne « Adresse : ... » ou « Domicile : ... » en entier ;
//! - une adresse de rue (un numéro puis « rue », « avenue », « chemin »...), jusqu'au prochain séparateur (« | »,
//!   « • », « - » entre deux espaces), avec le code postal et la ville qui la suivent ;
//! - la ligne « 57000 Metz » qui suit une ligne d'adresse retirée ;
//! - une ligne qui ne garde plus qu'une étiquette (« Tél : », « Mail : »).

use crate::envoi::adresse_valide;
use crate::postuler::telephone_dans;

/// Les mots qui annoncent une rue, après un numéro (sans accents, en minuscules).
const RUES: [&str; 20] = [
    "rue",
    "avenue",
    "av",
    "boulevard",
    "bd",
    "bld",
    "chemin",
    "allee",
    "allees",
    "impasse",
    "route",
    "quai",
    "square",
    "lotissement",
    "residence",
    "cite",
    "faubourg",
    "chaussee",
    "hameau",
    "place",
];

/// Les étiquettes des coordonnées : une ligne qui ne garde plus que l'une d'elles est retirée.
const ETIQUETTES: [&str; 14] = [
    "tel",
    "tél",
    "telephone",
    "téléphone",
    "portable",
    "mobile",
    "mail",
    "e mail",
    "email",
    "courriel",
    "adresse",
    "domicile",
    "contact",
    "coordonnees",
];

/// Un mot sans accents ni majuscules, sans la ponctuation autour.
fn plat(m: &str) -> String {
    m.trim_matches(|c: char| !c.is_alphanumeric())
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Un code postal français : cinq chiffres.
fn code_postal(m: &str) -> bool {
    let m = m.trim_matches(|c: char| !c.is_alphanumeric());
    m.len() == 5 && m.chars().all(|c| c.is_ascii_digit())
}

/// Un numéro de rue : « 12 », « 12bis », « 3, » (au plus 4 chiffres).
fn numero_de_rue(m: &str) -> bool {
    let m = plat(m);
    let chiffres = m.chars().take_while(char::is_ascii_digit).count();
    (1..=4).contains(&chiffres) && matches!(&m[chiffres..], "" | "bis" | "ter" | "b")
}

/// Une ligne qui n'est qu'un code postal et une ville (« 57000 Metz », « 57000 METZ CEDEX »).
fn ligne_ville(l: &str) -> bool {
    let mots: Vec<&str> = l.split_whitespace().collect();
    mots.first().is_some_and(|m| code_postal(m))
        && mots.len() <= 6
        && mots[1..].iter().all(|m| !m.chars().any(|c| c.is_ascii_digit()))
}

/// La ligne commence par une étiquette d'adresse (« Adresse : », « Domicile - »).
fn ligne_adresse(l: &str) -> bool {
    let premier = l.split(|c: char| c == ':' || c == '-' || c.is_whitespace()).find(|m| !m.is_empty());
    premier.map(plat).is_some_and(|m| m == "adresse" || m == "domicile")
}

/// Les mots d'une ligne, sans accents ni majuscules ni ponctuation.
fn mots_plats(l: &str) -> String {
    let reste: String = l.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    reste.split_whitespace().map(plat).collect::<Vec<_>>().join(" ")
}

/// Une ligne qui n'est qu'une étiquette de coordonnée (« Tél : », « E-mail »).
fn etiquette_seule(l: &str) -> bool {
    let t = mots_plats(l);
    !t.is_empty() && ETIQUETTES.iter().any(|e| plat(e) == t)
}

/// Une ligne qui ne dit plus rien : vide, de la ponctuation, ou une étiquette seule.
fn ligne_vide(l: &str) -> bool {
    mots_plats(l).is_empty() || etiquette_seule(l)
}

/// Les séparateurs d'une ligne de coordonnées.
fn separateur(c: char) -> bool {
    matches!(c, '|' | '•' | '·' | '/' | '\u{25CF}' | '\u{25AA}')
}

/// Retire de la ligne les adresses mail.
fn sans_mails(l: &str) -> String {
    let mut t = l.to_string();
    let trouvees: Vec<String> = l
        .split(|c: char| c.is_whitespace() || "<>()[]{};,\"'|".contains(c))
        .map(|m| m.trim_end_matches(['.', ':']))
        .map(|m| m.trim_start_matches([':', '-']))
        .filter(|m| m.contains('@') && adresse_valide(&m.to_lowercase()))
        .map(str::to_string)
        .collect();
    for m in trouvees {
        t = t.replacen(&m, "", 1);
    }
    t
}

/// Retire de la ligne les numéros de téléphone.
fn sans_telephones(l: &str) -> String {
    let mut t = l.to_string();
    // (au plus 5 numéros sur une ligne : la boucle s'arrête toujours)
    for _ in 0..5 {
        match telephone_dans(&t) {
            Some(n) if !n.is_empty() => t = t.replacen(&n, "", 1),
            _ => break,
        }
    }
    t
}

/// Retire de la ligne une adresse de rue (et le code postal et la ville qui la suivent). Rend la ligne, et vrai si
/// une adresse a été retirée.
fn sans_rue(l: &str) -> (String, bool) {
    // (les mots et leur position dans la ligne)
    let mots: Vec<(usize, &str)> =
        l.split_whitespace().map(|m| (m.as_ptr() as usize - l.as_ptr() as usize, m)).collect();
    for k in 0..mots.len() {
        let (debut, m) = mots[k];
        if !numero_de_rue(m) {
            continue;
        }
        // (« 12 rue », « 12, rue », « 12 bis rue »)
        let mut s = k + 1;
        if mots.get(s).is_some_and(|(_, x)| matches!(plat(x).as_str(), "bis" | "ter")) {
            s += 1;
        }
        let Some((_, rue)) = mots.get(s) else { continue };
        let r = plat(rue);
        if !RUES.contains(&r.as_str()) || s + 1 >= mots.len() {
            continue;
        }
        // (« place » seulement avec un article et un code postal sur la ligne : « 3 place de la Gare, 57000 Metz »,
        // pas « 1 place de stagiaire »)
        if r == "place"
            && (!matches!(plat(mots[s + 1].1).as_str(), "de" | "du" | "des" | "la" | "le" | "saint" | "st" | "d" | "l")
                || !l[debut..].split_whitespace().any(code_postal))
        {
            continue;
        }
        // La fin de l'adresse : le prochain séparateur après le code postal (ou la fin de la ligne)
        let apres = &l[debut..];
        let mut fin = apres.len();
        let mut vu_code = false;
        for (j, c) in apres.char_indices() {
            if j > 0 && !vu_code {
                vu_code = apres[..j].split_whitespace().any(code_postal);
            }
            let tiret = c == '-' && apres[..j].ends_with(' ') && apres[j + 1..].starts_with(' ');
            if separateur(c) || tiret {
                // (le code postal et la ville après le séparateur font partie de l'adresse)
                let suite = apres[j + c.len_utf8()..].trim_start();
                let code_ensuite = suite.split_whitespace().next().is_some_and(code_postal);
                if !vu_code && code_ensuite {
                    vu_code = true;
                    continue;
                }
                fin = j;
                break;
            }
        }
        let t = format!("{}{}", &l[..debut], &apres[fin..]);
        return (t, true);
    }
    (l.to_string(), false)
}

/// Remet au propre une ligne d'où quelque chose a été retiré : espaces doublés et séparateurs en trop au bord.
fn propre(l: &str) -> String {
    let t = l.split_whitespace().collect::<Vec<_>>().join(" ");
    let bord = |c: char| separateur(c) || c == '-' || c == ',' || c == ';' || c.is_whitespace();
    let t = t.trim_matches(bord).to_string();
    // (deux séparateurs qui se suivent après un retrait : un seul)
    let mut r = String::with_capacity(t.len());
    let mut dernier_sep = false;
    for mot in t.split(' ') {
        let sep = mot.chars().all(|c| separateur(c) || c == '-' || c == ',');
        if sep && dernier_sep {
            continue;
        }
        if !r.is_empty() {
            r.push(' ');
        }
        r.push_str(mot);
        dernier_sep = sep;
    }
    r
}

/// Le CV sans le téléphone, l'adresse mail ni l'adresse postale (le reste tel quel).
pub fn cv_sans_coordonnees(cv: &str) -> String {
    let mut sortie: Vec<String> = Vec::new();
    let mut adresse_avant = false;
    for ligne in cv.lines() {
        if ligne_adresse(ligne) || etiquette_seule(ligne) {
            adresse_avant = true;
            continue;
        }
        if adresse_avant && ligne_ville(ligne.trim()) {
            adresse_avant = false;
            continue;
        }
        let t = sans_telephones(&sans_mails(ligne));
        let (t, rue) = sans_rue(&t);
        adresse_avant = rue;
        if t == ligne {
            sortie.push(ligne.to_string());
            continue;
        }
        let t = propre(&t);
        if !ligne_vide(&t) {
            sortie.push(t);
        }
    }
    sortie.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un CV inventé avec ses coordonnées sous plusieurs formes : elles partent, le reste est gardé mot pour mot.
    #[test]
    fn coordonnees_retirees_du_cv() {
        let cv = "Jordan Exemple\n\
                  12 rue des Lilas\n\
                  57000 Metz\n\
                  Tél : 06 12 34 56 78\n\
                  Mail : jordan.exemple@exemple.fr\n\
                  \n\
                  EXPÉRIENCE\n\
                  2019 - 2021 : Cariste chez Entrepôts Exemple à Woippy, conduite de chariot CACES 3.\n\
                  Permis B, véhiculé.";
        let t = cv_sans_coordonnees(cv);
        for x in ["12 rue", "Lilas", "57000", "06 12", "@", "Tél", "Mail"] {
            assert!(!t.contains(x), "{x} : {t}");
        }
        assert_eq!(
            t,
            "Jordan Exemple\n\nEXPÉRIENCE\n2019 - 2021 : Cariste chez Entrepôts Exemple à Woippy, conduite de chariot \
             CACES 3.\nPermis B, véhiculé."
        );
    }

    #[test]
    fn coordonnees_sur_une_seule_ligne() {
        let t = cv_sans_coordonnees(
            "Jordan Exemple | 4 bis, avenue Foch, 57000 Metz | 06.12.34.56.78 | JORDAN.Exemple@Exemple.fr | Permis B",
        );
        assert_eq!(t, "Jordan Exemple | Permis B");
        let t = cv_sans_coordonnees("Jordan Exemple - 3 place de la Gare - 57000 Metz - +33 6 12 34 56 78 - Permis B");
        assert_eq!(t, "Jordan Exemple - Permis B");
        assert_eq!(cv_sans_coordonnees("Adresse : 8 impasse du Moulin, 54000 Nancy"), "");
        assert_eq!(cv_sans_coordonnees("Domicile\nCariste"), "Cariste");
        assert_eq!(cv_sans_coordonnees("Téléphone :\n06 12 34 56 78\nCariste"), "Cariste");
    }

    /// Contre-épreuve : ce qui ressemble à une coordonnée sans en être une reste.
    #[test]
    fn rien_d_autre_n_est_retire() {
        for l in [
            "2018 - 2020 : Préparateur de commandes, 35 000 colis par mois.",
            "Formation : 1 place de stagiaire obtenue en 2019.",
            "SIRET 0123456789012, de 2018 à 2020",
            "Disponible tout de suite, 57000 n'est pas une adresse ici.",
            "Je conduis sur la route depuis 10 ans.",
            "Compétences : Excel, Word, SAP.",
            "- Cariste",
        ] {
            assert_eq!(cv_sans_coordonnees(l), l);
        }
        // (une ville sans adresse avant elle reste : elle dit seulement où Jordan cherche)
        assert_eq!(cv_sans_coordonnees("57000 Metz"), "57000 Metz");
    }
}
