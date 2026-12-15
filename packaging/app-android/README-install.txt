FreeFlix — Android (préversion)
================================

Installation sans compte ni store
---------------------------------
1. Copiez freeflix-app-android-universal-debug-signed.apk sur le téléphone.
2. Ouvrez le fichier. Android demandera d'autoriser l'installation depuis cette
   source (Paramètres → Sécurité → Installer des applications inconnues).
3. Installez, puis ouvrez FreeFlix depuis le tiroir d'applications.

L'APK contient arm64-v8a, armeabi-v7a et x86_64.

Signature
---------
Cette préversion est signée avec la clé de debug Android : elle s'installe,
mais une future version publiée devra être signée avec une clé de release
stable (les mises à jour imposeront alors une réinstallation si la clé change).

État
----
La recherche des trois sources via le noyau Rust est branchée. Le lecteur lit
un flux HLS de démonstration ; les fiches détaillées, la lecture d'un résultat,
Ma liste et les téléchargements sont en cours.

Licence : GPL-3.0-or-later.
