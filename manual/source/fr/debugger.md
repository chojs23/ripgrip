# Débogueur

Vous pouvez exécuter ligne par ligne les fonctions, les procédures et les triggers PL/pgSQL et vérifier leurs variables.

## Configuration requise
for: PostgreSQL

Le serveur doit disposer de l’extension `pldbgapi`. Sur la plupart des serveurs, vous devez être superutilisateur pour l’installer.

```sql
CREATE EXTENSION pldbgapi;
```

Les programmes d’installation de PostgreSQL contiennent en général cette extension. La plupart des bases de données dans le cloud ne la prennent pas
en charge.

## Débogage d’une routine
where: Clic droit sur une routine > Déboguer
key: debug.resume

1. Cliquez à côté d’un numéro de ligne pour poser un point d’arrêt.
2. Vérifiez le SQL qui appelle la routine et renseignez les arguments. Pour un trigger, saisissez une instruction qui le déclenche.
3. Appuyez sur {debug.resume}.

La routine s’arrête au premier point d’arrêt. En dessous, vous voyez la pile d’appels et les variables, dont vous pouvez modifier la valeur.

| | |
| --- | --- |
| {debug.over} | Passer à la ligne suivante |
| {debug.into} | Entrer dans la routine appelée |
| {debug.out} | Sortir de la routine |
| {debug.caret} | Exécuter jusqu’au curseur |
| {debug.resume} | Exécuter jusqu’au point d’arrêt suivant |
| {debug.stop} | Arrêter |

Si vous cochez **Annuler les modifications à la fin**, ripgrip annule toutes les modifications de la routine.

: Le débogueur n’affiche pas les variables de type record. Avec l’option d’annulation, vous ne pouvez pas exécuter les procédures qui contiennent
`COMMIT`.
