//! The flag of a national team, named in French or in English.

use crate::api::language::plain_title;

const COUNTRIES: &str = "ad andorre/andorra|ae emirats arabes unis/united arab emirates|al albanie/albania|am armenie/armenia|ao angola|\
    ar argentine/argentina|at autriche/austria|au australie/australia|az azerbaidjan/azerbaijan|\
    ba bosnie herzegovine/bosnia and herzegovina/bosnie|be belgique/belgium|bf burkina faso|bg bulgarie/bulgaria|\
    bh bahrein/bahrain|bj benin|bo bolivie/bolivia|br bresil/brazil|by bielorussie/belarus|ca canada|\
    cd rd congo/dr congo/republique democratique du congo|cg congo|ch suisse/switzerland|ci cote d ivoire/ivory coast|\
    cl chili/chile|cm cameroun/cameroon|cn chine/china|co colombie/colombia|cr costa rica|cu cuba|cv cap vert/cape verde|\
    cy chypre/cyprus|cz tchequie/czechia/republique tcheque/czech republic|de allemagne/germany|dk danemark/denmark|\
    do republique dominicaine/dominican republic|dz algerie/algeria|ec equateur/ecuador|ee estonie/estonia|\
    eg egypte/egypt|es espagne/spain|et ethiopie/ethiopia|fi finlande/finland|fj fidji/fiji|fo iles feroe/faroe islands|\
    fr france|ga gabon|gb grande bretagne/great britain/royaume uni/united kingdom|gb-eng angleterre/england|\
    gb-nir irlande du nord/northern ireland|gb-sct ecosse/scotland|gb-wls pays de galles/wales|ge georgie/georgia|gh ghana|\
    gm gambie/gambia|gn guinee/guinea|gq guinee equatoriale/equatorial guinea|gr grece/greece|gt guatemala|\
    gw guinee bissau/guinea bissau|hn honduras|hr croatie/croatia|ht haiti|hu hongrie/hungary|id indonesie/indonesia|\
    ie irlande/ireland|il israel|in inde/india|iq irak/iraq|ir iran|is islande/iceland|it italie/italy|jm jamaique/jamaica|\
    jo jordanie/jordan|jp japon/japan|ke kenya|km comores/comoros|kr coree du sud/south korea|kw koweit/kuwait|\
    kz kazakhstan|lb liban/lebanon|li liechtenstein|lt lituanie/lithuania|lu luxembourg|lv lettonie/latvia|ly libye/libya|\
    ma maroc/morocco|md moldavie/moldova|me montenegro|mg madagascar|mk macedoine du nord/north macedonia|ml mali|\
    mr mauritanie/mauritania|mt malte/malta|mx mexique/mexico|mz mozambique|na namibie/namibia|ne niger|ng nigeria|\
    nl pays bas/netherlands|no norvege/norway|nz nouvelle zelande/new zealand|om oman|pa panama|pe perou/peru|\
    ph philippines|pl pologne/poland|ps palestine|pt portugal|py paraguay|qa qatar|ro roumanie/romania|rs serbie/serbia|\
    ru russie/russia|rw rwanda|sa arabie saoudite/saudi arabia|sd soudan/sudan|se suede/sweden|si slovenie/slovenia|\
    sk slovaquie/slovakia|sn senegal|sv salvador/el salvador|sy syrie/syria|tg togo|th thailande/thailand|\
    tn tunisie/tunisia|to tonga|tr turquie/turkey/turkiye|tw taiwan|tz tanzanie/tanzania|ua ukraine|ug ouganda/uganda|\
    us etats unis/united states/usa|uy uruguay|uz ouzbekistan/uzbekistan|ve venezuela|vn vietnam|ws samoa|\
    za afrique du sud/south africa|zm zambie/zambia|zw zimbabwe";

/// Nothing for a club. Monaco is left out: its teams are clubs.
pub(crate) fn flag(team: &str) -> Option<String> {
    let name = plain_title(team);
    // "France U20", "France F".
    let name = name
        .split(' ')
        .filter(|word| {
            !matches!(*word, "f" | "w" | "feminin" | "femmes" | "women")
                && !(word.starts_with('u') && word[1..].parse::<u8>().is_ok())
        })
        .collect::<Vec<_>>()
        .join(" ");
    if name.is_empty() {
        return None;
    }
    COUNTRIES.split('|').find_map(|line| {
        let (code, names) = line.split_once(' ')?;
        names
            .split('/')
            .any(|one| one == name)
            .then(|| format!("https://flagcdn.com/w320/{code}.png"))
    })
}

#[cfg(test)]
mod tests {
    use super::flag;

    #[test]
    fn national_teams_have_their_flag_and_clubs_do_not() {
        let code = |team: &str| {
            flag(team).map(|url| {
                url.trim_start_matches("https://flagcdn.com/w320/").replace(".png", "")
            })
        };
        for (team, wanted) in [
            ("France", "fr"), ("Grande-Bretagne", "gb"), ("Great Britain", "gb"),
            ("États-Unis", "us"), ("Cameroun", "cm"), ("Côte d'Ivoire", "ci"),
            ("République tchèque", "cz"), ("Tchéquie", "cz"), ("Guinée", "gn"),
            ("Guinée équatoriale", "gq"), ("Guinea-Bissau", "gw"), ("Irlande", "ie"),
            ("Ireland", "ie"), ("Irlande du Nord", "gb-nir"), ("Angleterre", "gb-eng"),
            ("France U20", "fr"), ("RD Congo", "cd"), ("Congo", "cg"), ("Niger", "ne"),
            ("Nigeria", "ng"), ("South Africa", "za"), ("Switzerland", "ch"),
        ] {
            assert_eq!(code(team).as_deref(), Some(wanted), "{team}");
        }
        for club in ["Monaco", "Paris", "Arsenal", "Manchester United", "Africa", "Real Madrid", "Leeds United", "United", ""] {
            assert_eq!(code(club), None, "{club}");
        }
    }
}
