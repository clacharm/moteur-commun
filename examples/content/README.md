# Maquette de contenu · Mon premier atelier

Ces fichiers illustrent le [contrat des éditeurs](../../docs/contenus-editeurs.md).
Le format v1 est proposé. sim_content lit aujourd’hui les ressources et la recette.
Les autres fichiers sont prévus aux phases suivantes. Un scénario déjà utilisable se
trouve dans [l’atelier de référence](../workshop/scenario.toml) : celui d’ici a des champs en avance.

| Document | Schéma à éprouver |
|---|---|
| [Catalogue](catalog.toml) | Ressources discrètes, unité de comptage par définition, quantum de masse facultatif. |
| [Agents](agents.toml) | Type d’agent minimal. |
| [Machine](machines/wood_cutter.toml) | Références de recettes, puissance, chaleur, maintenance, capacité et références visuelles. |
| [Recette](recipes/cut_wood.toml) | Durée strictement positive et quantités entières positives. |
| [Scénario](scenarios/first_workshop.toml) | Date UTC, budget en unités monétaires mineures, entrepôt initial distinct du tampon, instance positionnée en mètres, effectif et objectif. |
| Textes en [français](locales/fr.toml) et en [anglais](locales/en.toml) | Clés de traduction résolues par le client. |

Avec une alimentation suffisante, un cycle à vitesse nominale devrait transformer
une grume en quatre planches et une portion de sciure en 10 s. Il absorberait
15 000 J et dégagerait 3 500 J de chaleur inclus dans ce bilan. Si la sortie
compte toutes les unités et reste sans collecte, elle se remplit en dix cycles.
Vérifier qu’un onzième cycle ne réserve aucune grume. Les masses des produits
restent à préciser pour tester la conservation de masse.

Le scénario illustre la saisie d’un objectif. La caisse est référencée mais il manque
la gamme d’assemblage, l’alimentation et les transferts pour démontrer sa faisabilité.
Les chemins graphiques illustrent les champs de l’éditeur. Les médias restent à fournir.
Le scénario de référence du moteur conserve sa recette à deux entrées pour un produit.
