# MongoDB

## Collections

Les collections s’affichent sous forme de tables. Dans les deux champs en haut, vous pouvez saisir une condition et un ordre de tri avec la syntaxe de `find` et de `sort`.

Vous pouvez modifier des cellules, et ajouter ou supprimer des champs. Les modifications s’envoient de la même manière que dans les [tables](editing). Les objets et les tableaux s’ouvrent dans le panneau de valeur.

![Une collection avec un filtre et un tri](mongodb)

: Dans MongoDB, les transactions ne sont disponibles que sur les replica sets. Sur les autres serveurs, les modifications sont enregistrées une par une.

## Console

Dans une console, vous pouvez exécuter des commandes du shell Mongo telles que les suivantes :

- `db.orders.find({status: "new"}).sort({total: -1})`
- `show collections`
- `use store`

Les variables et les boucles JavaScript ne sont pas prises en charge.

![Une agrégation et son résultat](mongodb-console)

## Jeux de réplicas et connexion

Pour vous connecter à un jeu de réplicas, saisissez ses serveurs dans **Hôte**, séparés par des virgules. Les données sont lues sur le serveur primaire. Pour lire depuis un autre serveur, sélectionnez-le dans **Lire depuis**.

À la place d’un mot de passe, vous pouvez sélectionner un certificat client, LDAP, Kerberos, AWS IAM ou la connexion dans le navigateur (OIDC) dans **Connexion**.

## Import et export

Les fichiers JSON utilisent le même format que `mongoexport`. Les types des dates et des identifiants sont ainsi conservés.
