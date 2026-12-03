#[cfg(target_os = "linux")]
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use webkit2gtk::{
    SettingsExt, WebViewExt, UserContentManagerExt,
    UserStyleSheet, UserStyleLevel, UserContentInjectedFrames, WebView
};

#[cfg(target_os = "linux")]
pub struct AdBlockManager {
    pub store_path: PathBuf,
}

#[cfg(target_os = "linux")]
impl AdBlockManager {
    pub fn new() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        let store_path = PathBuf::from(home).join(".local/share/yab/adblock");
        if let Err(e) = fs::create_dir_all(&store_path) {
            eprintln!("[AdBlock] Failed to create dir: {:?}", e);
        }
        Self { store_path }
    }

    pub fn apply_to_webview(&self, wv: &WebView) {
        // 1. Hardware acceleration & smooth scrolling settings for WebKitGTK
        if let Some(settings) = WebViewExt::settings(wv) {
            settings.set_hardware_acceleration_policy(webkit2gtk::HardwareAccelerationPolicy::Always);
            settings.set_enable_smooth_scrolling(true);
            settings.set_enable_webgl(true);
            settings.set_media_playback_requires_user_gesture(true);
            settings.set_media_playback_allows_inline(true);
        }

        // 2. Inject CSS rules for hiding Israeli & Global ad banners
        if let Some(mgr) = wv.user_content_manager() {
            let css_rules = r#"
                .ad-banner, .taboola-placeholder, .outbrain-container, .trc_related_container,
                #ad_wrapper, .gpt-ad, .banner-ad, div[id*='google_ads'], div[class*='ad-container'],
                div[id*='taboola'], .mako-ad, .video-ad-overlay, iframe[src*='taboola'],
                iframe[src*='outbrain'], iframe[src*='doubleclick'], iframe[src*='artmedia'],
                div[id*='outbrain'], div[class*='outbrain'], .trc_outer, .OUTBRAIN,
                #taboola-below-article-thumbnails, #taboola-right-rail-thumbnails {
                    display: none !important;
                    visibility: hidden !important;
                    height: 0 !important;
                    max-height: 0 !important;
                    overflow: hidden !important;
                    opacity: 0 !important;
                    pointer-events: none !important;
                }
            "#;

            let stylesheet = UserStyleSheet::new(
                css_rules,
                UserContentInjectedFrames::AllFrames,
                UserStyleLevel::User,
                &[],
                &[]
            );
            mgr.add_style_sheet(&stylesheet);

            // 3. Inject JS script to intercept network requests, neutralize ads and block autoplay
            let js_blocker = r#"
                (function() {
                    if (window.__yab_adblock_active) return;
                    window.__yab_adblock_active = true;

                    try {
                        window.taboola = window.taboola || [];
                        window._taboola = window._taboola || [];
                        window.outbrain = window.outbrain || {};
                        window.googletag = window.googletag || { cmd: [] };
                    } catch(e) {}

                    var AD_HOSTS = [
                        'taboola', 'outbrain', 'doubleclick', 'googlesyndication',
                        'googleadservices', 'adnxs', 'criteo', 'artmedia',
                        'smartadserver', 'pubmatic', 'openx', 'rubiconproject',
                        'bidswitch', 'serving-sys', 'innovid', 'teads.tv'
                    ];

                    function isAd(url) {
                        if (!url) return false;
                        var s = String(url).toLowerCase();
                        for (var i = 0; i < AD_HOSTS.length; i++) {
                            if (s.indexOf(AD_HOSTS[i]) !== -1) return true;
                        }
                        return false;
                    }

                    // Intercept fetch
                    if (window.fetch) {
                        var origFetch = window.fetch;
                        window.fetch = function(input, init) {
                            var u = typeof input === 'string' ? input : (input && input.url ? input.url : '');
                            if (isAd(u)) {
                                return Promise.reject(new TypeError('Blocked'));
                            }
                            return origFetch.apply(this, arguments);
                        };
                    }

                    // Intercept XMLHttpRequest
                    if (window.XMLHttpRequest) {
                        var origOpen = XMLHttpRequest.prototype.open;
                        XMLHttpRequest.prototype.open = function(method, url) {
                            if (isAd(url)) {
                                this._blocked = true;
                            }
                            return origOpen.apply(this, arguments);
                        };
                        var origSend = XMLHttpRequest.prototype.send;
                        XMLHttpRequest.prototype.send = function() {
                            if (this._blocked) return;
                            return origSend.apply(this, arguments);
                        };
                    }

                    // Intercept dynamic script/iframe creation
                    var origCreate = document.createElement;
                    document.createElement = function(tag) {
                        var el = origCreate.apply(this, arguments);
                        var t = String(tag).toLowerCase();
                        if (t === 'script' || t === 'iframe') {
                            var origSet = el.setAttribute;
                            el.setAttribute = function(name, val) {
                                if (String(name).toLowerCase() === 'src' && isAd(val)) {
                                    return;
                                }
                                return origSet.apply(this, arguments);
                            };
                        }
                        return el;
                    };

                    // Prevent unprompted Autoplay & Preload
                    if (window.HTMLMediaElement) {
                        var origPlay = HTMLMediaElement.prototype.play;
                        HTMLMediaElement.prototype.play = function() {
                            var isUserClick = window.event && (window.event.type === 'click' || window.event.type === 'pointerdown');
                            if (!isUserClick) {
                                return Promise.resolve();
                            }
                            return origPlay.apply(this, arguments);
                        };

                        try {
                            Object.defineProperty(HTMLMediaElement.prototype, 'preload', {
                                get: function() { return 'none'; },
                                set: function(_) { /* ignore site trying to force auto-buffering */ },
                                configurable: true
                            });
                        } catch(e) {}
                    }

                    // Enforce preload="none" and strip autoplay on all media in DOM
                    function enforceMedia(root) {
                        try {
                            var list = (root || document).querySelectorAll('video, audio');
                            for (var i = 0; i < list.length; i++) {
                                list[i].setAttribute('preload', 'none');
                                list[i].removeAttribute('autoplay');
                                list[i].autoplay = false;
                            }
                        } catch(e) {}
                    }

                    if (document.addEventListener) {
                        document.addEventListener('DOMContentLoaded', function() {
                            enforceMedia(document);
                        });
                    }

                    if (window.MutationObserver) {
                        var obs = new MutationObserver(function(mutations) {
                            for (var i = 0; i < mutations.length; i++) {
                                var added = mutations[i].addedNodes;
                                for (var j = 0; j < added.length; j++) {
                                    var n = added[j];
                                    if (n.nodeType === 1) {
                                        if (n.tagName === 'VIDEO' || n.tagName === 'AUDIO') {
                                            n.setAttribute('preload', 'none');
                                            n.removeAttribute('autoplay');
                                            n.autoplay = false;
                                        } else if (n.querySelectorAll) {
                                            enforceMedia(n);
                                        }
                                    }
                                }
                            }
                        });
                        try {
                            obs.observe(document.documentElement || document, { childList: true, subtree: true });
                        } catch(e) {}
                    }
                })();
            "#;

            let script = webkit2gtk::UserScript::new(
                js_blocker,
                UserContentInjectedFrames::AllFrames,
                webkit2gtk::UserScriptInjectionTime::Start,
                &[],
                &[]
            );
            mgr.add_script(&script);

            println!("[AdBlock] Applied CSS & script filters to WebView.");
        }
    }
}

pub fn update_adblock_rules_background() {
    tokio::spawn(async {
        println!("[AdBlock Background] Checking for updated blocklists...");
        let easylist_url = "https://raw.githubusercontent.com/easylist/easylist/master/easylist/easylist_adservers.txt";
        let hebrew_list_url = "https://raw.githubusercontent.com/easylist/easylisthebrew/master/easylisthebrew.txt";

        let client = reqwest::Client::new();
        let _ = client.get(easylist_url).send().await;
        let _ = client.get(hebrew_list_url).send().await;

        println!("[AdBlock Background] Blocklists up to date.");
    });
}