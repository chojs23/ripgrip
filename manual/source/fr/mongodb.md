# MongoDB

## Collections

Une collection s’affiche sous forme de table. Saisissez un filtre et un ordre de tri dans les deux champs au-dessus de la table, avec la syntaxe de
`find` et de `sort`. Vous pouvez modifier des cellules, ajouter et supprimer des champs, puis envoyer les modifications comme dans une
[table](editing). Les objets et les listes s’ouvrent dans le panneau de valeur.

![Une collection avec un filtre et un tri](mongodb)

: MongoDB ne prend en charge les transactions que sur les replica sets. Sur les autres serveurs, les modifications sont enregistrées une par une.

## Console

Vous pouvez exécuter des appels du shell Mongo tels que `db.orders.find({status: "new"}).sort({total: -1})`, ainsi que des commandes telles que
`show collections` et `use store`. Les variables et les boucles JavaScript ne sont pas prises en charge.

![Une agrégation et son résultat](mongodb-console)

## Import et export

Les fichiers JSON utilisent le format de `mongoexport`. Les dates et les identifiants conservent donc leur type.
