# FreeFlix CLI App sur iPhone, sans payer Apple

Il faut iOS 15 ou plus récent, et un compte Apple gratuit.

## Installer

1. Installer **SideStore** en suivant <https://sidestore.io> (un ordinateur est nécessaire cette seule fois).
2. Sur l'iPhone, télécharger `freeflix-app-…-ios.ipa` depuis la page des versions de FreeFlix CLI App.
3. Dans SideStore, onglet **My Apps**, appuyer sur **+** et choisir ce fichier.

L'application vaut **7 jours**. Avant la fin, ouvrir SideStore et appuyer sur **Refresh All**.
Les vidéos et l'historique restent.

Pour voir les mises à jour dans SideStore, ajouter cette source :
`https://raw.githubusercontent.com/freedy237/freeflix-cli/main/packaging/app-ios/source.json`

## Différences avec Android

- Les téléchargements avancent tant que FreeFlix CLI App est ouvert. Quand on le quitte, ils
  s'arrêtent après quelques secondes et reprennent au retour.
- Les vidéos sont dans l'application **Fichiers**, dossier **FreeFlix CLI App**.
- La vidéo se met en pause quand on quitte l'application ; pas de petite fenêtre.
- Un compte gratuit permet trois applications de ce genre, SideStore compris.

## Pour publier

- GitHub fabrique le fichier : *Actions → app-installers → Run workflow → `ios`*.
- Une fois le `.ipa` publié : `python3 packaging/app-ios/write-source.py VERSION TAILLE DATE "Nouveautés"`,
  puis enregistrer `source.json`.
