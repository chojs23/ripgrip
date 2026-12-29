# Console de requêtes
Une console est un texte SQL rattaché à une source de données. Elle est enregistrée pendant la saisie et se retrouve après un redémarrage.

![Une console après trois instructions, dont une en erreur](console-ran)

## Exécuter
menu: Exécuter > Exécuter ou envoyer
key: run

{run} exécute l’instruction sous le curseur, ou la sélection. Le cadre vert la montre avant que vous appuyiez.

Ensuite, chaque instruction exécutée porte une marque dans la marge et sa durée à la fin. Survolez la marque d’une instruction en échec pour
lire l’erreur. Marque et durée disparaissent dès que l’instruction change.

Dans une sous-requête, ripgrip demande quelle partie exécuter :

![Le choix entre la sous-requête et l’instruction entière](console-choose)

Dans **Réglages** > **Éditeur SQL**, vous pouvez fixer ce choix : l’instruction entière, la requête la plus interne, tout ce qui suit le curseur
ou le texte complet.

Le bouton carré à côté de la flèche verte arrête une requête.

## Résultats

Chaque requête a son onglet en bas, nommé d’après sa table. Un commentaire au-dessus de la requête lui donne un meilleur nom :

```sql
-- Meilleurs clients depuis juillet
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

L’exécution suivante remplace les résultats. Pour en garder un, faites un clic droit sur l’onglet et choisissez **Épingler l’onglet**, ou
**Ouvrir dans un nouvel onglet** pour le sortir du panneau. **Comparer avec…** montre les différences avec un autre résultat.

Si une requête lit une seule table et contient sa clé primaire, le résultat est [modifiable](editing).

## Résultats sous les instructions
menu: Exécuter > Résultats sous leur instruction

Jusqu’à 10 lignes de chaque résultat s’affichent dans le texte, comme dans un notebook. Le bouton dans le coin envoie un résultat dans le panneau.

![Deux requêtes, chacune avec son résultat en dessous](console-below)

## Transactions

**Tx : auto** valide chaque instruction d’office. Avec **Tx : manuel**, rien n’est définitif avant un clic sur la coche. La flèche à côté
annule tout. ripgrip vous rappelle une transaction restée ouverte.

## Session et schéma

La liste en haut à droite fixe le schéma des noms écrits sans préfixe. `USE` et `SET search_path` le changent aussi.

Un clic sur la source de données permet d’exécuter la console sur une autre source, ou dans la session d’une autre console. Deux consoles dans la
même session partagent leurs tables temporaires et leurs transactions.

## Paramètres

Une requête avec `:name`, `?` ou `$1` demande les valeurs. La fois suivante, les dernières valeurs sont déjà remplies.

![Deux paramètres, et la requête avec leurs valeurs](console-parameters)

Les guillemets nécessaires sont ajoutés. Cochez **SQL** pour saisir une expression comme `now()`. Pour d’autres formes, comme `${name}`,
ajoutez un exemple dans les réglages.

## Historique
menu: Exécuter > Historique des requêtes
key: history

Tout ce que vous avez exécuté sur cette source de données, le plus récent d’abord. {=enter} insère une requête dans la console.

![D’anciennes requêtes, et un aperçu de celle qui est sélectionnée](console-history)

## Sortie

L’onglet **Sortie** liste chaque instruction avec sa durée, le nombre de lignes et les messages du serveur. **Journal SQL**, dans le menu
**Exécuter**, contient aussi les requêtes que ripgrip envoie lui-même.
