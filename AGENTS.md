# Moteur commun

**Pour utiliser le moteur depuis une autre application, lire seulement [docs/USING.md](docs/USING.md)**,
et [docs/API.md](docs/API.md) pour les signatures exactes. La suite concerne le développement du moteur.

Bibliothèque Rust déterministe et générique. Lire les spécifications et les
contrats dans docs/ avant toute évolution. La simulation reste utilisable sans
écran. Les contenus des applications sont externes et les éditeurs partagent la validation.

## Indépendance du moteur

Les applications connaissent le moteur, le moteur ne connaît aucune application.
Aucune mention d’un jeu dans le code, les exemples, les tests ou la documentation.
Seule exception : la section « Projects using this engine » du README.
Le contrat entre un jeu et le moteur s’écrit dans le dépôt du jeu.

## Documentation et tests

- Toute fonction publique a un commentaire Rustdoc : rôle, unités, erreurs.
- Une fonction ajoutée ou modifiée met à jour `docs/USING.md` dans le même commit. Ses exemples sont des tests.
- Régénérer l’index : `UPDATE_API=1 cargo test -p moteur_commun --test documentation`.
- Écrire les tests avec le code : cas normal, limites, refus sans effet. Une correction commence par un test qui échoue.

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
