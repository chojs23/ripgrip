# MongoDB
Les collections ressemblent à des tables, et la console accepte les appels du shell Mongo.

## Collections

Les champs au-dessus des documents sont ceux de `find` et de `sort`, avec la même syntaxe. Vous pouvez modifier des cellules, ajouter et retirer des
champs, puis envoyer, comme pour une [table](editing). Une cellule qui contient un objet ou une liste s’ouvre dans le panneau de valeur.

![Une collection avec un filtre et un tri](mongodb)

: Sans replica set, MongoDB n’a pas de transactions. Les modifications sont alors enregistrées l’une après l’autre.

## Console

Une chaîne d’appels à la fois, comme `db.orders.find({status: "new"}).sort({total: -1})`. `show collections`, `use store` et les autres
commandes habituelles fonctionnent aussi. Ce n’est pas une console JavaScript : il n’y a ni variables ni boucles.

![Une agrégation et son résultat](mongodb-console)

## Import et export

Les fichiers JSON sont écrits comme ceux de `mongoexport`, les dates et les ID gardent donc leur type.
