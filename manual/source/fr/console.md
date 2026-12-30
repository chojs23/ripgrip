# Console de requêtes

Une console sert à écrire et à exécuter du SQL. Chaque console est rattachée à une source de données. Le texte est enregistré automatiquement.

![Une console après l’exécution de trois instructions, dont une en erreur](console-ran)

## Exécution des instructions
menu: Exécuter > Exécuter ou envoyer
key: run

{run} exécute l’instruction sous le curseur ou le texte sélectionné. L’instruction qui sera exécutée est entourée d’un cadre vert.

Après l’exécution, l’état de l’instruction s’affiche devant celle-ci et la durée d’exécution à la fin. Si une instruction échoue, survolez l’icône
d’état pour lire le message d’erreur. L’état et la durée disparaissent lorsque vous modifiez l’instruction.

Si le curseur se trouve dans une sous-requête, ripgrip demande quelle partie exécuter.

![Le choix entre la sous-requête et l’instruction entière](console-choose)

Pour toujours exécuter la même partie, ouvrez **Réglages** > **Éditeur SQL** et choisissez l’instruction entière, la requête la plus interne, le texte
à partir du curseur ou le texte entier.

Pour arrêter une requête, cliquez sur le bouton carré à côté de la flèche verte.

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

Le résultat est remplacé lorsque vous exécutez de nouveau la requête. Pour le conserver, faites un clic droit sur son onglet et choisissez **Épingler
l’onglet**. **Ouvrir dans un nouvel onglet** déplace le résultat dans un onglet séparé, et **Comparer avec…** le compare à un autre résultat.

Si la requête lit une seule table et que le résultat contient la clé primaire, vous pouvez [modifier](editing) les lignes.

## Résultats sous les instructions
menu: Exécuter > Résultats sous leur instruction

Lorsque cette option est activée, jusqu’à 10 lignes de chaque résultat s’affichent directement sous l’instruction. Pour afficher le résultat dans le
panneau, cliquez sur le bouton situé dans son coin.

![Deux requêtes, chacune avec son résultat en dessous](console-below)

## Transactions

Avec **Tx : auto**, chaque instruction est validée immédiatement. Avec **Tx : manuel**, vous validez la transaction avec le bouton en forme de coche
et vous l’annulez avec la flèche située à côté. Si une transaction reste ouverte, ripgrip affiche un rappel.

## Session et schéma

Sélectionnez le schéma par défaut dans la liste en haut à droite. `USE` et `SET search_path` le modifient également.

Pour utiliser la console avec une autre source de données ou avec la session d’une autre console, cliquez sur le nom de la source de données. Les
consoles d’une même session partagent les tables temporaires et les transactions.

## Paramètres

Si une requête contient `:name`, `?` ou `$1`, ripgrip demande les valeurs au moment de l’exécution. Les champs contiennent déjà les valeurs de la
dernière exécution.

![Deux paramètres et la requête avec leurs valeurs](console-parameters)

Les guillemets sont ajoutés automatiquement. Pour saisir une expression telle que `now()`, cochez **SQL**. Si vous utilisez une autre notation, telle
que `${name}`, ajoutez-en un exemple dans les réglages.

## Historique
menu: Exécuter > Historique des requêtes
key: history

L’historique contient toutes les requêtes exécutées sur la source de données, de la plus récente à la plus ancienne. Appuyez sur {=enter} pour insérer
une requête dans la console.

![Les requêtes précédentes et un aperçu de la requête sélectionnée](console-history)

## Sortie

L’onglet **Sortie** répertorie les instructions exécutées avec leur durée, le nombre de lignes et les messages du serveur. Pour afficher les requêtes
envoyées par ripgrip lui-même, ouvrez **Journal SQL** dans le menu **Exécuter**.
