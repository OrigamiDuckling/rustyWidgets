pub struct Site {
    pub name: &'static str,
    pub detail: &'static str,
    pub url: &'static str,
}
pub const SITES: [Site; 4] = [
    Site {
        name: "Rainmeter Discover",
        detail: "Official directory of galleries and community resources.",
        url: "https://www.rainmeter.net/discover/",
    },
    Site {
        name: "DeviantArt",
        detail: "Browse the Rainmeter group’s curated skin gallery.",
        url: "https://www.deviantart.com/rainmeter/gallery",
    },
    Site {
        name: "Rainmeter Forums",
        detail: "Find skin releases, updates and help from creators.",
        url: "https://forum.rainmeter.net/viewforum.php?f=27",
    },
    Site {
        name: "Reddit  /  r/Rainmeter",
        detail: "Explore desktop setups and links to the skins they use.",
        url: "https://www.reddit.com/r/Rainmeter/",
    },
];
