# Recherche

## Tables, consoles et fichiers
menu: Navigation > Aller à
key: go-to

Vous pouvez rechercher par nom des tables, des colonnes, des consoles, des fichiers récents, des commandes et des réglages. Appuyez sur {go-to}, saisissez une partie du nom et sélectionnez un élément dans la liste.

![Les tables et les colonnes dont le nom contient cust](go-to)

## Commandes
menu: Aide > Rechercher une commande
key: commands

Vous pouvez rechercher par nom n’importe quelle commande de ripgrip et l’exécuter.

## Texte dans les fichiers
menu: Modifier > Rechercher dans les fichiers
key: find-in-files

Vous pouvez rechercher du texte dans toutes les consoles et dans les dossiers du panneau **Fichiers**. Les expressions régulières sont prises en charge.

Pour remplacer du texte, appuyez sur {replace-in-files}. Toutes les occurrences s’affichent avant le remplacement, et vous pouvez en exclure certaines.

Avec **Modèle SQL**, vous pouvez rechercher du SQL d’après sa structure. Les noms entre signes `$` représentent n’importe quel SQL ; les sauts de ligne et les commentaires sont ignorés. Par exemple, `nvl($a$, $b$)` trouve tous les appels de `nvl` à deux arguments, que vous pouvez remplacer par `coalesce($a$, $b$)`.

## Valeurs dans les tables
menu: Modifier > Rechercher dans les données
key: find-in-data

Si vous ne savez pas quelle table contient une valeur, vous pouvez la rechercher dans les données de toutes les tables.

![Trois produits avec le mot lamp](find-in-data)

La recherche exécute une requête par table. La durée et le nombre de lignes sont limités pour chaque table. Certaines occurrences peuvent donc manquer dans les résultats des grandes tables.

: Cette fonction n’est disponible que pour les bases de données SQL. La recherche ne porte pas sur les colonnes binaires.

## Positions précédente et suivante
key: back forward

Pour revenir à la position précédente, appuyez sur {back}. Pour passer à la position suivante, appuyez sur {forward}. Pour aller à l’endroit de votre dernière modification, appuyez sur {last-edit}.

## Signets
menu: Navigation > Basculer le signet
key: bookmark

Vous pouvez ajouter des signets à des lignes et à des onglets. Ils sont répertoriés dans le panneau **Signets**, où vous pouvez aussi ajouter une note à chacun d’eux.
