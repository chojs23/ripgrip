//! Puts the rows in an order in which another database takes them: each one after those that it refers to.

use std::collections::{HashMap, HashSet, VecDeque};

use super::{Place, Related, RelatedTable, places};

pub(super) struct Order {
    pub rows: Vec<Place>,
    /// Foreign keys that must be empty at first, by row, as the other row comes later.
    pub late: HashMap<Place, Vec<usize>>,
}

impl Related {
    pub(super) fn order(&self, included: &[Vec<bool>]) -> Order {
        let is_in = |(table, row): Place| included[table][row];
        // A row may refer to itself.
        let parents = |place: Place| {
            let parents = &self.tables[place.0].rows[place.1].parents;
            parents.iter().copied().filter(move |&(_, parent)| parent != place)
        };
        let tables = self.parents_first(included);
        let rank: HashMap<usize, usize> = tables.iter().enumerate().map(|(rank, &table)| (table, rank)).collect();

        let mut waits: HashMap<Place, usize> =
            places(included).map(|place| (place, parents(place).count())).filter(|(_, count)| *count > 0).collect();
        let mut ready = vec![VecDeque::new(); tables.len()];
        places(included)
            .filter(|place| !waits.contains_key(place))
            .for_each(|place| ready[rank[&place.0]].push_back(place));
        let mut stuck: VecDeque<Place> = places(included).filter(|place| waits.contains_key(place)).collect();
        let mut order = Order { rows: Vec::new(), late: HashMap::new() };
        let mut cut: HashSet<(Place, usize)> = HashSet::new();
        loop {
            // As many rows of one table as possible, so that one statement can have them all.
            while let Some(first) = ready.iter().position(|rows| !rows.is_empty()) {
                while let Some(place) = ready[first].pop_front() {
                    order.rows.push(place);
                    for &(index, child) in &self.tables[place.0].rows[place.1].children {
                        if is_in(child) && child != place && !cut.contains(&(child, index)) {
                            fulfil(&mut waits, child, &mut ready[rank[&child.0]]);
                        }
                    }
                }
            }
            while stuck.front().is_some_and(|place| !waits.contains_key(place)) {
                stuck.pop_front();
            }
            // The rest refers to each other in a circle, such as a department and its head.
            let Some(&start) = stuck.front() else { return order };
            let next = |place: Place| {
                parents(place).find(|&(index, parent)| waits.contains_key(&parent) && !cut.contains(&(place, index)))
            };
            let (mut path, mut seen, mut place) = (Vec::new(), HashMap::new(), start);
            while let Some((index, parent)) = next(place).filter(|_| !seen.contains_key(&place)) {
                seen.insert(place, path.len());
                path.push((place, index));
                place = parent;
            }
            let circle = &path[seen.get(&place).copied().unwrap_or_default()..];
            let can_be_empty = |&&((table, _), index): &&(Place, usize)| !self.tables[table].emptied(index).is_empty();
            // Nobody checks a virtual one, so its row can come too early.
            let is_free = |&&((table, _), index): &&(Place, usize)| self.tables[table].references[index].is_virtual;
            let free = circle.iter().find(is_free);
            let link = free.or_else(|| circle.iter().find(can_be_empty));
            if let Some(&(place, index)) = link.filter(|_| free.is_none()) {
                order.late.entry(place).or_default().push(index);
            }
            // If none can be empty, the other database has to check the keys at the end. It only got the rows
            // because it can.
            let Some(&(place, index)) = link.or(circle.first()) else { return order };
            cut.insert((place, index));
            fulfil(&mut waits, place, &mut ready[rank[&place.0]]);
        }
    }

    /// The tables with rows. In a circle, one of them has to come too early.
    fn parents_first(&self, included: &[Vec<bool>]) -> Vec<usize> {
        let mut left: Vec<usize> = (0..self.tables.len()).filter(|&table| included[table].contains(&true)).collect();
        let mut order = Vec::new();
        while !left.is_empty() {
            let is_ready = |table: &usize| {
                let mut targets = self.tables[*table].references.iter().map(|reference| reference.target);
                targets.all(|target| target == *table || !left.contains(&target))
            };
            let next = left.iter().position(is_ready).unwrap_or(0);
            order.push(left.remove(next));
        }
        order
    }
}

impl RelatedTable {
    /// The columns to leave empty so that a foreign key refers to nothing yet.
    pub(super) fn emptied(&self, reference: usize) -> Vec<usize> {
        let columns = self.references[reference].columns.iter().copied();
        columns
            .filter(|&column| !self.info.columns[column].not_null && !self.info.columns[column].primary_key)
            .collect()
    }
}

fn fulfil(waits: &mut HashMap<Place, usize>, place: Place, ready: &mut VecDeque<Place>) {
    let Some(count) = waits.get_mut(&place) else { return };
    *count -= 1;
    if *count == 0 {
        waits.remove(&place);
        ready.push_back(place);
    }
}
