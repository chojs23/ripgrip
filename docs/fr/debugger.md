# Débogueur

Vous pouvez exécuter ligne par ligne des fonctions, des procédures et des triggers écrits en PL/pgSQL, et vérifier les valeurs de leurs variables.

## Configuration requise
for: PostgreSQL

Le débogueur nécessite l’extension `pldbgapi` sur le serveur. Pour l’installer, exécutez le SQL suivant. Sur la plupart des serveurs, vous devez pour cela disposer des droits de superutilisateur.

```sql
CREATE EXTENSION pldbgapi;
```

La plupart des programmes d’installation de PostgreSQL contiennent cette extension. En revanche, la plupart des bases de données dans le cloud ne la proposent pas.

## Déboguer une routine
where: Clic droit sur une routine > Déboguer
key: debug.resume

1. Cliquez à côté d’un numéro de ligne pour poser un point d’arrêt.
2. Vérifiez le SQL qui appelle la routine et saisissez les arguments. Pour un trigger, saisissez une instruction qui le déclenche.
3. Appuyez sur {debug.resume}.

L’exécution s’arrête au premier point d’arrêt. Les variables et la pile d’appels s’affichent sous le code, et vous pouvez modifier les valeurs des variables. Pour continuer, utilisez les raccourcis suivants :

| | |
| --- | --- |
| {debug.over} | Passer à la ligne suivante |
| {debug.into} | Entrer dans la routine appelée |
| {debug.out} | Sortir de la routine actuelle |
| {debug.caret} | Exécuter jusqu’au curseur |
| {debug.resume} | Exécuter jusqu’au point d’arrêt suivant |
| {debug.stop} | Arrêter |

Si vous cochez **Annuler les modifications à la fin**, toutes les modifications effectuées par la routine sont annulées à la fin du débogage.

: Les variables de type record ne sont pas affichées. Les procédures qui contiennent `COMMIT` ne peuvent pas être exécutées avec l’option d’annulation.
