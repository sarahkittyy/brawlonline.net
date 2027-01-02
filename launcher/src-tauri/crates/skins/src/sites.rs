//! The Install list of the Skins page is of several sites at once: GameBanana's, SSBM Nucleus's and, before both, our own
//! server's (own_mods.rs). Each site has pages of its own; here they become one list in the order asked for.

use crate::checked::Checked;
use crate::listing::{Gamebanana, ListingItem, ListingPage, ListingQuery, ListingSort, SkinListing, GAMEBANANA};
use crate::nucleus::{self, NUCLEUS};
use ppo_core::Scope;
use std::cmp::Reverse;
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

const LOG: Scope = Scope::new("skins/sites");
/// The entries of a page.
const PER_PAGE: usize = 50;
/// The lists whose places are kept: the page reads one on as it is scrolled.
const LISTS: usize = 6;

/// Where a site's next part is.
enum Next {
    Gamebanana(u32),
    Nucleus { name: Option<&'static str>, cursor: Option<String> },
    End,
}

/// One site's list, read up to here.
struct Site {
    next: Next,
    here: VecDeque<ListingItem>,
}

impl Site {
    fn new(next: Next) -> Site {
        Site { next, here: VecDeque::new() }
    }

    /// Reads on until there is an entry, or no more. Answers whether its entries are of checked mods.
    async fn fill(&mut self, query: &ListingQuery, checked: &Checked) -> Result<bool, String> {
        let mut marked = false;
        while self.here.is_empty() {
            match &mut self.next {
                Next::End => break,
                Next::Gamebanana(page) => {
                    let mut got = Gamebanana.list(query, *page).await?;
                    checked.drop_hidden(&mut got.items).await;
                    marked |= checked.mark(&mut got.items, &Gamebanana).await;
                    self.next = if got.more { Next::Gamebanana(*page + 1) } else { Next::End };
                    self.here.extend(got.items);
                }
                Next::Nucleus { name, cursor } => match nucleus::part(query, *name, cursor.as_deref()).await {
                    Ok((items, next)) => {
                        marked = true;
                        self.next = if next.is_some() { Next::Nucleus { name: *name, cursor: next } } else { Next::End };
                        self.here.extend(items);
                    }
                    // (The other site's are still there.)
                    Err(e) => {
                        LOG.warn(format!("SSBM Nucleus: {e}"));
                        self.next = Next::End;
                    }
                },
            }
        }
        Ok(marked)
    }
}

struct List {
    query: ListingQuery,
    /// The sites asked for; none: every one.
    only: Vec<String>,
    sites: Vec<Site>,
    /// The pages made so far.
    pages: u32,
    /// The entries of each site taken so far.
    taken: Vec<usize>,
    had: HashSet<String>,
    checked: bool,
}

/// Which of the sites' first entries comes next. Where the sites' numbers say nothing of each other (how often a mod is
/// downloaded depends on how many go there), they take turns.
fn first(sites: &[Site], taken: &[usize], sort: ListingSort) -> Option<usize> {
    let heads = || sites.iter().enumerate().filter_map(|(i, s)| Some((i, s.here.front()?)));
    match sort {
        ListingSort::Popular | ListingSort::Viewed | ListingSort::Liked => heads().min_by_key(|(i, _)| taken[*i]),
        ListingSort::New => heads().min_by_key(|(_, h)| Reverse(h.added)),
        ListingSort::Updated => heads().min_by_key(|(_, h)| Reverse(h.refreshed)),
        ListingSort::Name => heads().min_by_key(|(_, h)| h.name.to_lowercase()),
    }
    .map(|(i, _)| i)
}

impl List {
    fn new(query: &ListingQuery, only: &[String]) -> List {
        let of = |site: &str| only.is_empty() || only.iter().any(|o| o == site);
        let mut sites = Vec::new();
        if of(GAMEBANANA) {
            sites.push(Site::new(Next::Gamebanana(1)));
        }
        // (Nucleus features none.)
        if of(NUCLEUS) && !query.featured {
            let names = match query.fighter {
                Some(f) => nucleus::names_of(f).into_iter().map(Some).collect(),
                None => vec![None],
            };
            sites.extend(names.into_iter().map(|name| Site::new(Next::Nucleus { name, cursor: None })));
        }
        List { query: query.clone(), only: only.to_vec(), taken: vec![0; sites.len()], sites, pages: 0, had: HashSet::new(), checked: false }
    }

    async fn page(&mut self, checked: &Checked) -> Result<ListingPage, String> {
        let mut items = Vec::new();
        while items.len() < PER_PAGE {
            let query = &self.query;
            for marked in futures::future::join_all(self.sites.iter_mut().map(|s| s.fill(query, checked))).await {
                self.checked |= marked?;
            }
            let Some(i) = first(&self.sites, &self.taken, self.query.sort) else { break };
            self.taken[i] += 1;
            // (A mod of two fighters is in both their lists.)
            items.extend(self.sites[i].here.pop_front().filter(|item| self.had.insert(item.id.clone())));
        }
        self.pages += 1;
        let more = self.sites.iter().any(|s| !s.here.is_empty() || !matches!(s.next, Next::End));
        Ok(ListingPage { items, more, checked: self.checked })
    }
}

/// The lists the page is reading.
#[derive(Default)]
pub struct Sites {
    lists: Mutex<VecDeque<Arc<tokio::sync::Mutex<List>>>>,
}

impl Sites {
    /// Page `page` (from 1) of the sites' skins that `query` asks for; `only`: of these sites; none: of every one.
    pub async fn list(&self, query: &ListingQuery, only: &[String], page: u32, checked: &Checked) -> Result<ListingPage, String> {
        let lists = || self.lists.lock().unwrap_or_else(|e| e.into_inner());
        if page > 1 {
            let known: Vec<_> = lists().iter().cloned().collect();
            for list in known {
                let mut list = list.lock().await;
                if list.query == *query && list.only == only && list.pages + 1 == page {
                    return list.page(checked).await;
                }
            }
        }
        // (From its start: also when the launcher started anew under an open page.)
        let mut list = List::new(query, only);
        for _ in 1..page {
            list.page(checked).await?;
        }
        let made = list.page(checked).await?;
        let mut lists = lists();
        lists.push_front(Arc::new(tokio::sync::Mutex::new(list)));
        lists.truncate(LISTS);
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(of: &[(&str, u64)]) -> Site {
        let here = of.iter().map(|(name, added)| ListingItem { name: (*name).into(), id: (*name).into(), added: *added, ..Default::default() }).collect();
        Site { next: Next::End, here }
    }

    fn order(sort: ListingSort) -> String {
        let mut sites = [site(&[("a", 9), ("d", 5), ("e", 1)]), site(&[("B", 7), ("c", 6)])];
        let mut taken = [0, 0];
        let mut out = String::new();
        while let Some(i) = first(&sites, &taken, sort) {
            taken[i] += 1;
            out.push_str(&sites[i].here.pop_front().unwrap().name);
        }
        out
    }

    #[test]
    fn sites_are_one_list() {
        assert_eq!(order(ListingSort::Popular), "aBdce");
        assert_eq!(order(ListingSort::New), "aBcde");
        assert_eq!(order(ListingSort::Name), "aBcde");
    }

    #[test]
    fn a_fighter_melee_doesnt_have_is_gamebananas_alone() {
        let sites = |fighter, featured| List::new(&ListingQuery { fighter, featured, ..Default::default() }, &[]).sites.len();
        assert_eq!((sites(None, false), sites(Some(39), false), sites(Some(0), false), sites(Some(0), true)), (2, 1, 3, 1));
        let only = |site: &str, fighter| List::new(&ListingQuery { fighter, ..Default::default() }, &[site.to_owned()]).sites.len();
        assert_eq!((only(GAMEBANANA, Some(0)), only(NUCLEUS, Some(0)), only(NUCLEUS, Some(39))), (1, 2, 0));
    }
}
