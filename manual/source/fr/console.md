# Console de requêtes

Dans une console, vous écrivez et exécutez du SQL. Chaque console appartient à une source de données. ripgrip enregistre automatiquement le texte.

![Une console après l’exécution de trois instructions, dont une en erreur](console-ran)

## Exécution des instructions
menu: Exécuter > Exécuter ou envoyer
key: run

{run} exécute l’instruction sous le curseur ou le texte sélectionné. Un cadre vert entoure l’instruction que ripgrip va exécuter.

Après l’exécution, l’état apparaît devant l’instruction et la durée derrière. Si une instruction échoue, survolez l’icône d’état pour lire le message
d’erreur. L’état et la durée disparaissent lorsque vous modifiez l’instruction.

Si le curseur se trouve dans une sous-requête, ripgrip demande quelle partie exécuter.

![Le choix entre la sous-requête et l’instruction entière](console-choose)

Pour toujours exécuter la même partie, ouvrez **Réglages** > **Éditeur SQL** et choisissez l’instruction entière, la requête la plus interne, le texte
à partir du curseur ou le texte entier.

Le bouton carré à côté de la flèche verte arrête une requête.

## Résultats

Le résultat de chaque requête s’ouvre dans un onglet sous la console. L’onglet porte le nom de la table. Pour lui donner un autre nom, écrivez un
commentaire au-dessus de la requête.

```sql
-- Meilleurs clients depuis juillet
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

Si vous exécutez de nouveau la requête, le nouveau résultat remplace l’ancien. Pour conserver un résultat, faites un clic droit sur son onglet et
choisissez **Épingler l’onglet**. **Ouvrir dans un nouvel onglet** déplace le résultat dans un onglet séparé, et **Comparer avec…** le compare à un
autre résultat.

Si la requête lit une seule table et que le résultat contient la clé primaire, vous pouvez [modifier](editing) les lignes.

## Résultats sous les instructions
menu: Exécuter > Résultats sous leur instruction

Avec cette option, ripgrip affiche jusqu’à 10 lignes de chaque résultat sous l’instruction. Pour ouvrir un résultat dans le panneau, cliquez sur le
bouton dans son coin.

![Deux requêtes, chacune avec son résultat en dessous](console-below)

## Transactions

Avec **Tx : auto**, ripgrip valide chaque instruction après son exécution. Avec **Tx : manuel**, vous validez la transaction avec le bouton en forme
de coche et vous l’annulez avec la flèche située à côté. Si vous laissez une transaction ouverte, ripgrip affiche un rappel.

## Session et schéma

Sélectionnez le schéma par défaut dans la liste en haut à droite. `USE` et `SET search_path` le modifient aussi.

Pour utiliser la console avec une autre source de données ou avec la session d’une autre console, cliquez sur le nom de la source de données. Les
consoles d’une même session partagent les tables temporaires et les transactions.

## Paramètres

Si une requête contient `:name`, `?` ou `$1`, ripgrip demande les valeurs lorsque vous l’exécutez. Il remplit les champs avec les valeurs de la
dernière exécution.

![Deux paramètres et la requête avec leurs valeurs](console-parameters)

ripgrip ajoute lui-même les guillemets. Pour saisir une expression telle que `now()`, cochez **SQL**. Si vous utilisez une autre notation, telle que
`${name}`, ajoutez-en un exemple dans les réglages.

## Historique
menu: Exécuter > Historique des requêtes
key: history

L’historique contient les requêtes que vous avez exécutées sur la source de données, les plus récentes en premier. Appuyez sur {=enter} pour insérer
une requête dans la console.

![Les requêtes précédentes et un aperçu de la requête sélectionnée](console-history)

## Sortie

L’onglet **Sortie** répertorie les instructions exécutées avec leur durée, le nombre de lignes et les messages du serveur. Pour voir les requêtes que
ripgrip envoie lui-même, ouvrez **Journal SQL** dans le menu **Exécuter**.
