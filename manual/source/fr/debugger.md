# Débogueur

Le débogueur permet d’exécuter ligne par ligne les fonctions, les procédures et les triggers PL/pgSQL et d’en vérifier les variables.

## Configuration requise
for: PostgreSQL

Le serveur doit disposer de l’extension `pldbgapi`. Son installation nécessite généralement les droits de superutilisateur.

```sql
CREATE EXTENSION pldbgapi;
```

La plupart des programmes d’installation de PostgreSQL contiennent cette extension. La plupart des bases de données dans le cloud ne la prennent pas
en charge.

## Débogage d’une routine
where: Clic droit sur une routine > Déboguer
key: debug.resume

1. Cliquez à côté d’un numéro de ligne pour poser un point d’arrêt.
2. Vérifiez le SQL qui appelle la routine et renseignez les arguments. Pour un trigger, saisissez une instruction qui le déclenche.
3. Appuyez sur {debug.resume}.

La routine s’arrête au premier point d’arrêt. Les variables et la pile d’appels s’affichent en dessous. Vous pouvez modifier la valeur des variables.

| | |
| --- | --- |
| {debug.over} | Passer à la ligne suivante |
| {debug.into} | Entrer dans la routine appelée |
| {debug.out} | Sortir de la routine |
| {debug.caret} | Exécuter jusqu’au curseur |
| {debug.resume} | Exécuter jusqu’au point d’arrêt suivant |
| {debug.stop} | Arrêter |

Si vous cochez **Annuler les modifications à la fin**, toutes les modifications effectuées par la routine sont annulées.

: Les variables de type record ne sont pas affichées. Les procédures qui contiennent `COMMIT` ne peuvent pas être exécutées avec cette option.
