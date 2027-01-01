# Contenus, scénarios et éditeurs communs

Complément aux [directives pour les applications](architecture-clients.md). Architecture cible
à valider. Existent à ce stade : sim_core, sim_engine, sim_units,
sim_resources, sim_industry, sim_localization, sim_persistence, un sim_content limité aux ressources et aux recettes, et un
sim_scenario limité aux stocks, aux machines et aux commandes de départ.

## Répartition des sept responsabilités

Le moteur possède les formats, leur interprétation et les opérations d’édition.
Chaque application fournit les types propres à son univers et les paquets de contenu.
Un projet indépendant, provisoirement nommé **Éditeurs communs**, assemble le
registre de l’application choisie et propose trois interfaces. Les flèches indiquent une
dépendance vers une bibliothèque. Le graphique décrit des modules logiques.

```mermaid
flowchart TD
  subgraph Outils[Projet Éditeurs communs]
    Egui[Application Rust egui] --> Studio[Session commune]
    Web[Client web] --> Wasm[Adaptateur Rust WASM]
    Wasm --> Studio
    Bevy[Éditeur spatial Bevy] --> Studio
  end
  subgraph Moteur[Moteur Rust sans écran]
    Studio --> sim_editor
    Studio --> sim_localization
    sim_editor --> sim_scenario
    sim_editor --> sim_content
    sim_cli --> sim_scenario
    sim_cli --> sim_localization
    sim_scenario --> sim_content
    sim_scenario --> sim_engine
    sim_scenario --> sim_rules
    sim_content --> sim_validation
    sim_content --> sim_schema
    sim_validation --> sim_schema
    sim_rules --> sim_core
    sim_engine --> sim_core
    sim_engine --> Industrie[Modules industriels]
  end
  sim_content --> Data[(Paquets TOML)]
  App[Application cliente] --> sim_scenario
  App --> Extension[Extensions propres à l’application]
  Extension --> sim_engine
```

| Responsabilité cible | Premier emplacement proposé | Contrat à livrer |
|---|---|---|
| sim_schema | sim_content::schema | Registre des types, propriétés, contraintes et références. Export des métadonnées. |
| sim_validation | sim_content::validation | Diagnostics structurés et résolution des références, en appelant les invariants métier des domaines. |
| sim_content | Bibliothèque sim_content | Lecture et écriture de documents, paquets, dépendances, surcharges, catalogue immuable et clés typées. |
| sim_localization | Bibliothèque sim_localization (livrée) | Catalogues linguistiques, vérification des paramètres et repli par langue. |
| sim_scenario | Bibliothèque sim_scenario | Transformation d’un scénario validé en état initial complet et reproductible. |
| sim_rules | sim_scenario::rules | Compilation des déclencheurs et évaluation déterministe sur les observations, avec émission d’intentions. |
| sim_editor | Bibliothèque sim_editor lors du premier outil | Documents ouverts, propositions de modification, annulation et rétablissement, validation et prévisualisation. |

Créer sim_content avec le premier catalogue testé, puis sim_scenario pour le premier
démarrage externe. Garder les modules internes tant que leurs utilisateurs et leurs
dépendances coïncident. Extraire par exemple sim_schema si un outil doit décrire
les types sans embarquer le lecteur TOML. Les formules de capacité et de durée
restent dans leurs domaines. Le registre en expose les contraintes réutilisables.

sim_scenario prépare les définitions validées et appelle la façade de construction
du moteur. À l’exécution, le pilote du scénario lit les faits et envoie les commandes
des règles via cette façade. Chaque extension déclare ses schémas, ses prédicats et
ses actions à l’assemblage. Le moteur peut ainsi ignorer les types de chaque univers.
Les clés de message et leurs arguments restent dans le journal. Le client résout
la langue demandée, puis sa langue parente, puis la langue par défaut du paquet.
Une clé absente à tous les niveaux produit un diagnostic et s’affiche telle quelle.
Changer la langue doit préserver l’ordre des objets et l’état simulé.

## Une propriété pilote son formulaire

Pour le premier essai, décrire les champs en Rust dans le module propriétaire,
puis générer leur description portable. Chaque descripteur contient un chemin
stable, une clé de libellé et d’aide, un type, une cardinalité, une unité,
des bornes inclusives, une précision, une valeur par défaut éventuelle, un statut
modifiable et une suggestion de contrôle. Les contraintes entre champs restent
vérifiées par la bibliothèque partagée. Les widgets interrogent le même registre.

| Propriété | Type et contraintes proposés | Contrôle par défaut |
|---|---|---|
| energy.nominal_power_w | Réel en W, 0 à 100 000 dans le profil d’exemple | Champ numérique avec unité |
| efficiency_percent | Réel de 0 à 100 % | Curseur et saisie précise |
| inputs[].resource | Référence vers une ressource du catalogue actif | Liste filtrable |
| duration_seconds | Durée entière en s, minimum 1 | Sélecteur de durée |
| position | Trois coordonnées en m dans un repère explicite | Trois champs et déplacement dans la scène |
| color | Quatre canaux sRGB entre 0 et 255, alpha inclus | Palette |
| graphics.model | Chemin relatif au paquet, extension .glb | Sélecteur de fichier |
| production.recipes | Liste de références de recettes compatibles, sans doublon | Sélection multiple |

Exemple de description exportable, à valider avec le premier éditeur :

```json
{
  "schema_version": 1,
  "owner": "machine",
  "path": "energy.nominal_power_w",
  "label_key": "property.nominal_power",
  "kind": "decimal",
  "unit": "W",
  "minimum": 0,
  "maximum": 100000,
  "required": true,
  "editable": true,
  "widget": "number"
}
```

La limite de 100 kW appartient à ce profil de machine. Un autre profil peut
autoriser une autre plage. Conserver les décimales exactes au chargement, par
exemple 353,15 K donnent 353 150 mK. Rejeter une précision non représentable,
les valeurs non finies et les chemins sortant du paquet. Pour les dates et
quantités larges, convenir de chaînes décimales côté web afin d’éviter les
pertes lors du passage en JavaScript.

## Trois interfaces pour une même session

| Interface | Premier usage | Critère de réception |
|---|---|---|
| Rust et egui | Parcourir le catalogue, modifier une recette et afficher les diagnostics. | Un champ ajouté au registre apparaît automatiquement avec unité et bornes. |
| Web et Rust compilé en WebAssembly | Partager un formulaire et valider un paquet dans le navigateur. Django peut gérer comptes, stockage et révisions. | Les mêmes octets donnent les mêmes erreurs en CLI et dans le navigateur. Revalider côté serveur avant publication. |
| Bevy | Éditer cartes et scènes, positionner les machines ou les modules, inspecter un objet en 3D et lancer une prévisualisation accélérée. | Déplacer une instance, annuler, rétablir, enregistrer puis rouvrir dans les deux autres interfaces sans perte. |

La session commune reçoit un ensemble de documents en mémoire. Les adaptateurs
fournissent les fichiers du disque, du navigateur ou du serveur. L’opération
d’édition indique révision attendue, instance, propriété et valeur proposée.
En cas de révision obsolète, conserver le document et demander une nouvelle lecture.
Un brouillon peut rester invalide avec diagnostics. Seule une révision validée
peut démarrer une simulation. La prévisualisation possède son propre état jetable.
Distinguer historique d’édition et journal de commandes de la partie.

**Adaptateur Bevy commun aux applications et aux éditeurs.** Le placer dans le projet
client, en bibliothèque réutilisable. Un plugin client associe un identifiant
d’instance stable à une entité de vue temporaire. La sélection retrouve la définition
et génère l’inspecteur. Un déplacement à la souris affiche un aperçu, puis soumet
à la session une modification en coordonnées du scénario lors du relâchement.
Résoudre grille, repère, unités, collisions et zones autorisées avant validation.
En simulation, le même geste produit une commande datée soumise aux permissions.
Recréer les entités de vue après restauration. Les chemins de modèles et icônes
restent des références opaques pour le moteur. Seul le client charge les médias.

Distinguer le temps des images, le temps du pilote et celui de l’agenda.
Lors d’une prévisualisation, interpoler les dernières projections pour l’affichage.
Tester à 30 et 144 images/s ainsi qu’en CLI avec les mêmes commandes simulées.
Comparer le journal et l’état aux mêmes dates. La fermeture de la vue doit laisser
le pilote utilisable. La compilation du moteur et du validateur doit rester possible
sans dépendance graphique, même transitive.

## Première livraison proposée avant le rendu graphique

1. Charger la [découpeuse et son scénario](../examples/content/README.md) et
   détecter les références rompues en CLI. Vérifier la réécriture sans perte de commentaires.
2. Exposer le schéma de la machine, ses diagnostics et les références compatibles.
   Générer le premier formulaire egui et tester la modification de puissance.
3. Réutiliser la session dans le navigateur. Comparer les erreurs sur le même corpus
   valide et invalide, y compris version inconnue et quantité hors plage.
4. Mettre en place la scène Bevy avec des volumes simples. Vérifier l’édition de
   position et la sélection croisée entre inspecteur et scène avant les modèles finaux.
5. Ouvrir deux catalogues différents via des registres distincts. Ajouter les formulaires
   pour recettes, technologies, scénarios et campagnes. Brancher le pilote dès que
   les commandes métier existent.

Les choix de versions et de dépendances graphiques appartiennent au projet éditeurs.
Le premier test de séparation consistera à construire la CLI et à valider les mêmes
données sur une machine dépourvue d’écran.
