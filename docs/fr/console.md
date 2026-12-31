# Console de requêtes

Une console est un éditeur dans lequel vous écrivez et exécutez du SQL. Chaque console appartient à une source de données, et son texte est enregistré automatiquement. Pour renommer une console, faites un clic droit dessus dans l’explorateur et sélectionnez **Renommer…**.

![Une console après l’exécution de trois instructions, dont une en erreur](console-ran)

## Exécuter des instructions
menu: Exécuter > Exécuter ou envoyer
key: run

Appuyez sur {run} pour exécuter l’instruction sous le curseur. Si du texte est sélectionné, seule la sélection est exécutée. Un cadre vert indique l’instruction qui sera exécutée.

Après l’exécution, l’état s’affiche devant l’instruction, et la durée après celle-ci. En cas d’erreur, placez le pointeur sur l’icône d’état pour voir le message d’erreur.

Si le curseur se trouve dans une sous-requête, vous pouvez choisir d’exécuter la sous-requête ou l’instruction entière.

![Le choix entre la sous-requête et l’instruction entière](console-choose)

Pour toujours exécuter la même partie, ouvrez **Réglages** > **Éditeur SQL** et sélectionnez l’une des options suivantes :

- L’instruction entière sous le curseur
- La requête la plus interne sous le curseur
- Toutes les instructions, de celle sous le curseur jusqu’à la fin
- Tout le texte

Pour arrêter une requête en cours, cliquez sur le bouton carré à côté d’**Exécuter**.

## Résultats

Les résultats des requêtes s’affichent dans des onglets sous la console. Par défaut, un onglet porte le nom de la table. Si vous écrivez un commentaire au-dessus de la requête, ce commentaire sert de nom.

```sql
-- Meilleurs clients depuis juillet
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

Si vous exécutez de nouveau la requête, le nouveau résultat remplace le précédent. Faites un clic droit sur l’onglet d’un résultat pour utiliser les commandes suivantes :

- **Épingler l’onglet** conserve le résultat lorsque vous exécutez de nouveau la requête.
- **Ouvrir dans un nouvel onglet** déplace le résultat dans un onglet séparé.
- **Comparer avec…** compare le résultat à un autre.

Si le résultat provient d’une seule table et contient la clé primaire, vous pouvez y [modifier](editing) les données.

Pour voir la requête d’un résultat, cliquez sur **Afficher la requête** dans la barre d’outils. Vous pouvez copier la requête ou cliquer sur **Aller à la requête** pour la retrouver dans la console.

## Résultats sous les instructions
menu: Exécuter > Résultats sous leur instruction

Si vous activez cette option, jusqu’à 10 lignes de chaque résultat s’affichent directement sous l’instruction. Pour afficher un résultat dans le panneau, cliquez sur le bouton situé dans son coin.

![Deux requêtes, chacune avec son résultat en dessous](console-below)

## Transactions

Par défaut, l’option **Tx : auto** est sélectionnée et chaque instruction est validée après son exécution. Pour exécuter plusieurs instructions dans une même transaction, sélectionnez **Tx : manuel**. Vous pouvez alors valider la transaction avec le bouton en forme de coche et l’annuler avec le bouton en forme de flèche situé à côté. Le niveau d’isolation se sélectionne dans la même liste.

Dans PostgreSQL, si une instruction échoue, seule cette instruction est annulée et vous pouvez poursuivre la transaction.

Si une transaction reste ouverte longtemps, une notification s’affiche. Si vous fermez une console alors qu’une transaction est ouverte, celle-ci est annulée.

## Session et schéma

Sélectionnez le schéma par défaut dans la liste en bas à droite de l’éditeur. Les instructions `USE` et `SET search_path` modifient aussi le schéma par défaut.

Pour utiliser la console avec une autre source de données, cliquez sur le nom de la source de données. Vous pouvez également y sélectionner la session d’une autre console. Les consoles qui utilisent la même session partagent les tables temporaires et les transactions.

## Paramètres

Si une requête contient des paramètres tels que `:name`, `?` ou `$1`, une boîte de dialogue s’ouvre à l’exécution pour vous permettre de saisir les valeurs.

![Deux paramètres et la requête avec leurs valeurs](console-parameters)

Les guillemets sont ajoutés automatiquement. Pour saisir une expression SQL telle que `now()`, cochez **SQL**. Pour utiliser des paramètres dans un autre format, tel que `${name}`, ajoutez un exemple de ce format dans les réglages.

## Historique
menu: Exécuter > Historique des requêtes
key: history

L’historique répertorie les requêtes que vous avez exécutées sur une source de données, en commençant par la plus récente. Sélectionnez une requête et appuyez sur {=enter} pour l’insérer dans la console ou sur {=shift-delete} pour la supprimer de l’historique.

![Les requêtes précédentes et un aperçu de la requête sélectionnée](console-history)

## Sortie

L’onglet **Sortie** affiche les instructions exécutées, avec leur durée, le nombre de lignes et les messages du serveur. Pour voir les requêtes que ripgrip exécute en interne, sélectionnez **Journal SQL** dans le menu **Exécuter**.
