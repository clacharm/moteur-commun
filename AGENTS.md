# Moteur commun

Bibliothèque Rust déterministe pour deux jeux. Lire les spécifications et les
contrats dans docs/ avant toute évolution. La simulation reste utilisable sans
écran. Les contenus des jeux sont externes et les éditeurs partagent la validation.

## Travail et mémoire APMP

- À la reprise, exécuter `apmp resume`, puis vérifier le statut et l’historique Git.
- Consigner les décisions durables avec `apmp record decision` et les résultats
  d’expériences avec `apmp record experiment`. Garder .apmp local.
- Commiter dès qu’un changement cohérent est vérifié, y compris les décisions
  documentaires. Sélectionner les fichiers concernés et contrôler le diff indexé.
- Après chaque étape et avant la fin de session, lire `apmp status`, publier avec
  `apmp checkpoint --expect <révision>` et contrôler avec `apmp audit`.
  Indiquer état, preuves, limites, références et prochaine action reproductible.
- Code et commits en anglais, explications et Rustdoc en français. Lancer
  `scripts/ci.sh` après chaque phase. Distinguer les API livrées des propositions.
- Respecter les consignes Copier de CLAUDE.md et la revue par branche et PR.
