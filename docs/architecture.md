# Architecture

A native Jellyfin client in Rust and gpui. Themes and plugins run in the client, so any server works unmodified.

## Crates

| Path | Name | Job | May depend on gpui |
| --- | --- | --- | --- |
| `crates/text` | `jfc-text` | The texts of the app in each language | No |
| `crates/secret` | `jfc-secret` | Windows protection for server tokens and plugin secrets | No |
| `crates/books` | `jfc-books` | Open EPUB, PDF and comic books | No |
| `crates/css` | `jfc-css` | Parse CSS, match selectors, return computed styles | No |
| `crates/plugins` | `jfc-plugins` | Run JavaScript and TypeScript plugins on their own thread | No |
| `crates/core` | `jfc-core` | Jellyfin API, sessions, settings, theme store, mpv | No |
| `src` | `jellyfin-client` | The gpui app | Yes |

The app connects CSS, plugins and the Jellyfin API. The plugin runtime and core share the secret storage crate.

Before `jfc-core` opens a TLS connection to the Jellyfin server, it asks the DNS for a key for Encrypted Client Hello (ECH). With a key, the handshake does not show the server's name. API requests, the live connection and the relay that mpv plays from all work this way, and `crates/core/src/api/ech.rs` has the rules.

User data lives in `%APPDATA%/jellyfin-client`, or in `JELLYFIN_CLIENT_DIR` when set. Tests always set it.

```text
settings.json
quick.css
themes/<name>.css
themes/cache/
plugins/<id>/manifest.json
plugins/<id>/index.ts
plugins/<id>/data.json
```

## Live connection

Every user who is signed in has one WebSocket to the server. The server announces titles that come or go (`LibraryChanged`), and what was watched or marked on another device (`UserDataChanged`). `src/remote.rs` owns the connection, and `src/live.rs` decides what the open page does with a message.

- Marks change at once, also on the pages in the history and in the next part of a list. If the lists of the page depend on them, or if titles have come or gone, the app asks the server for the page again. It waits until 2 seconds after the last message, but at most 10 seconds after the first one, and 10 seconds after the refresh before.
- This refresh is not `load`. The user can be in the middle of something, so it leaves the selection, the scroll position, dialogs and chosen tracks alone, and plugins get no event. While a video, a photo, a book or a menu is open, the refresh waits. An answer that comes when a menu has just opened is thrown away, because the menu belongs to a place on the page.
- After an error the page or the row stays as it is, and nobody sees a message. The app tries again after 10, 30 and 60 seconds, and then waits for the next message.
- When a page loads and the server does not send one of its rows, the old one stays too, also in the copy on the disk, and the app asks again. If Home never had that row, a message names it until it comes.
- A row of Home does not wait for the others. While Home loads, a row that is still on its way is empty in `Content::rows` and noted in `Content::lost`, so `keep_lost` puts the old one there. A Home that has no rows yet shows each one when it comes, and a later one goes between them, but not while a menu is open. The app asks for three rows at the same time, from the top down. While a finger moves the page or a row, new rows wait (`rests`).
- The refresh uses `client`, not `loader`, so that opening something does not cut it off. It waits for a part that is on its way and drops the one that "Next" would show, because its titles are as old as the page.
- After a lost connection or after sleep nobody knows which messages are missing, so the app asks for the page again. `live_tick` sees sleep as a gap between two ticks. On Android the connection is closed while another app is in front, unless remote control is on, and coming back counts like sleep. All connections can be dead then without a sign of it, so the app takes new ones for everything.
- The server sends a message to only one connection of a device. During SyncPlay that is the one of the group, so the app closes its own, and the group hands the messages on.
- "Allow remote playback control" decides whether the server offers this device to others. When it is off, commands do nothing, and the app takes back what it has told the server about the device before.
- After "Play on" the media keys are for the other device if nothing plays here. `order_for` in `src/keys.rs` says what each one does. The server has orders to rewind and to go forward, but they carry no length, so the app sends the new position. A device that cannot seek gets nothing.
- On a desktop the system sends the media keys to a program with media controls, on Linux over MPRIS. `src/media_keys.rs` makes them for the player, and `target_media_keys` for what the other device plays while nothing plays here. The system knows the app by one name, so `play_from` takes the ones of the other device away before the player gets its own. On Linux only one window can have the name on the bus. `free_name` asks for it first, and a second window adds `.instance` and the number of its process.
- Another device can open a title here with `DisplayContent`, which carries its id. On a TV and a phone, channels, programs and libraries have no page of a title, and on a TV photos have none either. `open_in_place` goes back to the page from before and opens what a click opens there: the list or sheet of a program, the library or the viewer. A channel opens its list or sheet too and does not start, because Jellyfin Web sends this command for every page of a title that the user opens while it controls the app. With a slow server the next command can come before the title is here. `open_shown` puts the new title in the place of the old one then, so that Back does not lead there. If a film has started in the meantime, nothing opens.
- `server_action` sends an order such as "Remove from collection" or "Restart server", also while the page still loads. `Orders` sends the next one when the one before it is done. Then the app asks for the page again if it is still the open one, and it shows an error on any page.

## What is on now

A program ends while its card is on the screen. Once a minute `src/on_now.rs` looks for channels on Home and on the page with the channels whose program is over, and asks for all of them in one request. The player asks for the program of its channel in the same way. The guide has the times of its programs and only draws again. So does the page with the channels on a phone, which shows how much of a program is over. An open guide starts at the present again when its time is over, on every version. A user who has gone back to an earlier time stays there.

When a recording ends, the server sends no message. The app then asks for the open page with the recordings or the schedule again, once for each end and 10 to 70 seconds after it. A phone also draws the schedule, the recordings and an open sheet about a program again every minute. If the server records longer than the program, it says later that the file has changed, and the app asks then (`records_longer`).

`Show::state` has the words for a program and `Show::orders` its buttons. Both end with the program. When somebody cancels a recording on another device, the message has an id that no program knows. If the list or the sheet of a program is open that is recorded, `tv_follow_timers` asks for the planned recordings and takes the mark away.

## Settings

A setting belongs to the user, so it lives in the Jellyfin profile on the server. The user signs in on another computer and finds the app as they left it. Jellyfin Web and the Android TV app keep home sections and skip lengths in the same place, so a change in one of them shows up in the others.

| Kind | Where | Examples |
| --- | --- | --- |
| Jellyfin has a field | User configuration | Audio and subtitle language, subtitle mode, libraries left out of Recently Added |
| Jellyfin Web has a key | Display preferences `usersettings`, client `emby` | `homesection0` to `homesection9`, `skipBackLength`, `skipForwardLength` |
| Only this app has it | Display preferences `usersettings`, client `Jellyfin Client` | Subtitle style, header buttons, episode captions, sorting and filters of each library |
| It depends on the computer | `settings.json` only | Language, device name, window, tray, scale, audio device, decoder, cache size, bitrate limit, folder of the downloads |

The server says 10 seconds for `skipBackLength` when the user has never chosen it. The app takes 10 only if its own object has `seek_backward` too, and 30 otherwise. It writes both when the user changes the setting.

`settings.json` also holds a copy of the profile settings. The app uses it when the server does not answer. When the server answers, the profile wins.

Three lists in `crates/core/src/store.rs` say where each setting lives. A test fails if a new setting is in none of them.

`src/settings.rs` has every setting with a list of values, in the order of the desktop, and one sentence for each that says what it does. The desktop and the TV draw their pages from it, so a new setting appears on both. `place` in `src/tv/settings.rs` decides which group of the TV has it. A test fails when a setting is neither on the TV nor in the list of those that cannot do anything there.

Server tokens, plugins and their settings stay in `settings.json` and the plugin folders. They can hold secrets.

## Screensaver

"Backdrops" shows artwork from the library, "Logo" the moving logo on black. Both start and stop by the same rules. The points about artwork, songs and age limits are for "Backdrops". Titles are movies and shows.

- Only a playing video, a running photo slideshow and user input hold it off. A paused video, an open photo and an open book do not.
- The input that closes it does nothing else. A paused video is still paused afterwards, at the same position.
- It never stops music or audiobooks. While they play, it shows the cover, title and artist or author, and changes with each song or chapter.
- By default it starts after 30 minutes and shows only titles rated up to PG or TV-PG.
- The age limit counts NC-17, X and titles marked as unrated as 18, above R and TV-MA, although the server gives some of them 17 or no number. Titles without any rating, with one the server does not know, or above 18 only appear with no limit.
- The age limit uses the rating names from the server (`Localization/ParentalRatings`). `maxOfficialRating` with `hasParentalRating` lets unrated titles through on Jellyfin 10.11.
- Artwork comes from the same library as what is open, from all libraries, or from one the user picks.
- A movie or a show about a holiday only appears from a month before that day until a week after it. `src/holidays.rs` looks for the names of 23 holidays in the title and the description, in English and in the language of the app. A title with two holidays appears around both. If that is half of a library or more, the artwork comes from all libraries meanwhile. A server with nothing else shows them all year.
- Each holiday has one date for all countries. Thanksgiving, Independence Day and the days for mothers and fathers are the American ones, and Easter is the western one. Holidays that follow the moon can be two days off, and Passover a month in 2043.
- Its settings are in the Jellyfin profile.
- On a TV the app keeps the device on, because it would go to sleep before the screensaver starts. "When the remote is not used" under Display turns that off. That setting stays on the device. Without a screensaver, and on the sign-in page, the TV may sleep.

## New and next episodes

The rows "Latest ..." of Home have one line below the name of a show. It says which episode the user is in or which one comes next. Only a show without a next episode, because the user has watched it, says what is new. `Items/Latest` knows neither. So `src/news.rs` asks, and `crates/core/src/news.rs` finds out what is new.

- `News::read` takes the episodes in the rows "Continue Watching" and "Next Up" of the same page. Nobody asks for these shows.
- The others get a question of their own, `AT_ONCE` of them at the same time, and each line shows when its answer comes. The ones on the screen come first. This starts with the first rows, also with the ones from the disk, because a slow server can need a minute for its last row. A show whose marks are still on their way has to wait, because only they say whether the user has begun it.
- A show without a next episode gets a second question, about its episodes. A show that nobody has begun starts with season 1, also when the server names a special before it.
- New is what came to the server in the 24 hours before the newest episode of the show, and that episode. If the first episodes of a season are new, the app asks for all episodes of the show, because only these say whether the season is whole.
- `News::fresh` has the shows whose words are right. A message of the live connection takes out the shows of its titles, and only these get a new question. Without a live connection every visit to Home asks again.
- The rows have the height of the line from the start. `home-news` next to the stored rows of Home keeps the words for the next start, for 30 days like the rows.
- On a TV the words at the top of Home have the same line, where the years of a show were.

## Slow servers

Some answers take a weak server half a minute, and nobody waits that long for a page. So a page shows what is here, and asks for the rest behind it. `Page::load` hands each part to `publish`, and `src/browse.rs` has the code.

- Names and pictures of 100 shows are ready 12 times sooner than the same list with `UserData`, `ChildCount` and `RecursiveItemCount`, because for these the server counts the episodes of each show. `ItemsQuery::is_light` leaves them out. A library with shows, albums or collections loads like this, and so do the titles of a person, an artist, a genre, a studio, a year and a collection.
- `marks_come_later` names these pages. `Desktop::load_marks` asks for the marks as soon as the titles are there, in small parts, from the upper end of the window on. After an error it asks again. When all marks are here, `save_marked` puts the library on the disk.
- The list itself comes as a whole, because "Play All" and a slideshow take the titles from the page.
- A film can be in such a list too. Without its marks it would start at the beginning and lose its place, so `with_marks` gets them before it plays.
- The seasons of a show and the rows "Latest ..." also come without marks first. `Page::load` hands them to `publish` and brings the marks itself, because there are only a few.
- For films, episodes and songs the counts cost nothing, so their libraries come in one go. A refresh too, because it stays behind the page.
- A list from the disk keeps its old marks until the new ones are here (`Content::take_marks`).
- The page of a show has its episodes and seasons first. The marks of the seasons, the extras, the similar titles and the collections come after that. Somebody who opens an episode and comes back finds what was there, and the page goes on from it (`has_rows_of`).
- Each page has connections of its own (`start_page`). They close when the user leaves it before everything is here, so the next page has the server for itself.
- With a slow server the live connection comes late too. Only after 30 seconds (`LATE`) the app takes it for one that has missed something, and asks for the page again.

## Loading ahead

The server scales a picture when somebody asks for it the first time, and that can take seconds. So the app loads what comes next while the user looks at a page. The code is in `src/ahead.rs`.

- It works the same on a desktop, a phone and a TV. Only what makes a screen differs. That is the window, or rows and cards on a TV.
- Five threads load pictures, first the ones on the screen, then the ones of the next screen with the nearest first. The next screen is further down, and further to the right in rows that scroll. It waits until all pictures on this one are here. One thread always stays free for the screen, and only one loads ahead while the page itself still loads.
- When the pictures on the screen are here, `load_part` loads the next part of a long list. In the TV guide, Live TV and the recordings on a desktop "Next" shows it at once, with its first pictures, and asks the server again.
- In a library, in the favorites, in Live TV on a phone and in every list on a TV the part joins the list, before it or after it. The titles that are there keep their places, even when the list on the server has changed meanwhile. The app leaves out a title that is there already, and drops a part that does not touch the list, unless the selection has left the list. Loading the page again brings the other changes.
- The next remote images in the image editor load the same way. "Next" shows them without another request.
- A part ahead that fails shows no error. "Next" asks again and shows it then. In a list without "Next" that happens when the selection or the window gets close to the missing titles. The message goes away when they come.
- All of this goes through `Desktop::loader`, a `Client` with the same session and its own connections. `stop_loading` closes them when the user opens something or leaves the page. The app shows no error then, and the picture does not count as missing. A request that is still connecting goes on until the server answers or the time limit is over.
- While a video, a photo or a book covers the page, the app loads no pictures and no parts for it.
- A picture that is not on the screen does not draw the page again.

## Long lists on a desktop and a phone

`src/grid.rs` has the lines of libraries, and of the favorites on a desktop. It also finds the rows of Live TV on a phone. The titles come in parts, and at most 600 stay in memory, with the functions of `src/tv/library.rs`. `is_grid` says which pages work like this. `library` in `src/ui.rs` draws them for a desktop, and `src/phone/library.rs` for a phone.

- Only the lines in the window and one line above and below it are built. Empty space stands for the others, so a frame takes as long with 3,000 titles as with 100.
- A theme can make cards higher or give them margins, so `Lines` measures the lines that were drawn. The others count as high as these on average, until they come into the window.
- `Lines` remembers which title is in the first line of the window, and where that line was. When lines above turn out to be higher, when titles come or go, or when the window gets another width, it scrolls the page so that this line stays in its place.
- In the order of the names a letter scrolls the list to its titles, and the letter of the first line is the one in color. In another order a letter hides the titles without it on a desktop, and on a phone the letters are not there.
- `Lines::start_below` says what covers the upper end of the window, like the status bar of a phone. A title that a letter leads to starts below that.
- When the page is asked for again, the answer has only the titles around the first one in the window. `Seen` adds the next parts until the window is full, because a list that has changed drops all its old titles.
- The first title after a jump can still be on its way. `aim` waits for it, because nobody can select a gray card.
- The decoded pictures of the titles near the window stay. The others leave the memory. Their files stay as well while another page is open, so that going back shows them at once.

## Automatic speed

"Automatic" in the quality list plays the original if the connection carries it, and else the highest speed of the list that it does carry. When in doubt it plays the original. It is on until the user chooses something else, unless "Video quality" in the settings has a limit. "Original" and a chosen speed count until the player closes. `crates/core/src/automatic.rs` has the rule, and `crates/core/src/api/line.rs` measures the connection.

- The app times what it loads anyway, which is the video itself, pictures and downloads. Less than 96 KB says nothing about the speed, so small pictures count together. All of that only shows that the connection is at least that fast. Lists do not count, because Jellyfin compresses them.
- If that is not enough for a video, the app asks the server for 2 MB of test data before it starts. What else comes at the same time counts too, because it shares the connection.
- One short gap in so little data makes a fast connection look slow. So the app asks again before it takes a lower speed, as long as there is time, and the highest result counts. All tests and the question whether the account may convert videos take a second at most.
- After two minutes a slow connection can be a fast one again, so the next title asks again. A connection that was fast enough is not asked again for an hour. In another network this device has another address.
- The connection has to carry a tenth more than the video needs.
- A lower speed comes during playback only if less was loaded than played in each third of the last 12 seconds. A conversion gives way when it would stop within 4 seconds. The original has to stand still first, because then the app asks for test data once more. The disk of the server can be the slow part too, and the test data does not come from there. That test takes three seconds at most. If the connection carries the original, or the server does not answer, the original goes on and nobody asks again.
- When nothing at all has come for 4 seconds, the connection was gone, and the speed stays. It also stays when the app has mostly waited for the server to begin its answers, because then the conversion is too slow and not the connection. In the last minute a switch would take longer than it saves.
- A part that the user goes through at 3x changes nothing, because the speed never goes up during playback. The next title starts with what is known by then.
- If the server cannot convert a video, "Automatic" plays the original.
- Music, live TV, videos from another server and titles on the disk stay as they are. In a SyncPlay group the speed changes only with the title, because the others would have to wait.

## Search

A desktop, a phone and a TV search the same way. The code is in `src/tv/search.rs`. `library` in `src/ui.rs` draws the rows for a desktop, and `src/phone/search.rs` draws them for a phone.

- `RESULTS` has the rows and their kinds of titles, and every row is a request of its own. In a single list, hundreds of episodes would come before the first movie.
- The rows of the word before stay until something is found for the new word, or until all answers are here and there is nothing.
- A row starts with 60 titles on a TV and with 20 elsewhere. `tv_more_results` loads as many again when the user comes close to the end of the row, until the server has no more. The cards that are far from the screen are not built.
- Every search has connections of its own, like every page. They close when the user types on or leaves the page before all of the results are here. When a search is over, `finder` keeps them for the next page.
- If a request fails, the other rows stay, and a message says that some are missing.
- Going back to a search puts its word into the field again.
- Only a phone shows suggestions of the server until somebody types, and a row with people. The server finds people under `Persons`, so `results` asks there.

## Pages of titles

`details` in `src/ui.rs` draws the page of a title for a desktop, `src/tv/title.rs` draws it for a TV, and `src/phone/title.rs` for a phone. What they say comes from the same functions. On a phone the titles without a form in `Form::of`, like music and books, still have the page of the desktop.

- `open_card` gives the page what the list knows about the title, `tv.known`. So the poster, the name, the facts and the buttons are there at once, and "Loading..." stands below them until the server answers. They work already. What only the answer has must not move a button to where another one was. So the button of a show always has room for a long number. Only the button for the trailer comes later, and for half a second after that the row takes no click (`has_moved_buttons`).
- The button of a show or a season plays `tv_next`, and `play_label` says which episode that is. For a show the server knows it. For a season `next_in` finds it. After the user has marked that episode as watched, the button asks the server. If everything is watched, all of it plays again, and the specials come last.
- `Page::load` puts the season with the next episode into the row "Episodes" on the page of a show. A TV asks for it itself, because the user picks the season there. The row starts at the next episode. When another one comes next, `show_next` brings it into view, if it is not there already. A season can have hundreds of episodes, so only the cards of this screen and the next one are built. `is_far` finds the others, which have a place without content.
- `tracks_with` says which audio track and which subtitles play for a choice in the lists. "Auto" shows what it takes.

## Places and dialogs

- `refresh` asks the server for the page again and shows what is there until the answer comes. `reload` starts at the top with an empty page. It is for another list, another part of one, or another filter.
- `View` has what a page needs to come back as the user has left it. That is its content, how far the page and its rows are scrolled, and the open section of the settings.
- When rows come or go, `keep_shelves` finds each one again by its name. The first rows of a page have no places yet, so the row of a season can start at the open episode.
- `change_rows` shows at once that a title was moved, removed or deleted, and the answer of the server follows.
- Escape, Back and the B button close the dialog that is on top, with `close_dialog`, and do nothing else. The dialog of a plugin lies over the others.
- `Desktop::ask` asks before the app signs out or resets the keys. Enter, OK and Escape give the answer that changes nothing. A TV asks with a list at the side.
- On a TV the dialogs of a title are lists at the side. `show_dialog` hands them to `src/tv/dialogs.rs`. "Identify" is a page there, `Page::Identify`. `Tv::asked` has what the list is about. Loading and saving is the same code for both.
- A list whose lines come from the server opens at once and says that it loads. `tv_wait_for` gives it a number, so that the answer for an older list is not taken for this one.
- Back in such a list leads to the line that has opened it, see `List::steps`.
- While titles are selected on a TV, OK marks a card or takes the mark away, holding OK opens what can be done with all of them, and Back ends the selection.
- While the app signs in with what it has saved, it shows only the name of the server and "Cancel". A wrong password stays in its field. When the user picks another server or changes the address, `leave_server` empties the field and stops what still runs for the server before.

## Titles on the disk

`crates/core/src/offline` loads films, episodes, songs and their pictures, so that they play without the server.

- Every account has its own folder, and every title one in it, with its files and `title.json`. The file of a title has the ending `.part` until it is whole, and `title.json` is there before its first byte. So the app can end at any point, and the next start sees from the files what is missing.
- The store deletes only files with names that it gives itself, see `is_ours`. A folder goes when nothing else is in it. Everything else there belongs to the user, and the store does not follow links. Before the files of a title go, `title.json` gets the name `removed.json`, so that the next start can finish a removal.
- `Inner` has what the pages ask for, and nobody writes a file while its lock is held. Who changes the files of a title calls `reserve` first, so two changes come one after the other and the last one is on the disk.
- One window of the app looks after the downloads. It locks a file in `offline/` in the folder of the settings. Another window shows and plays the titles, keeps marks, and refuses every other change. When the first one ends, it reads the folder again and takes its place. A second lock in the folder of the downloads is held while a title loads, for two computers that use the same folder. Android has no such locks, but only one process either.
- One thread loads one title after the other. `WaitsFor` says why nothing loads. After a lost connection it tries again after 1, 2, 4, 8, 15 and then every 60 seconds.
- A title fails only if the server itself says so. Before that, and before an unexpected answer changes a file, the store asks for the id of the server. A proxy that says 404 while Jellyfin starts, or the sign-in page of a hotel, has another answer to that, and the queue waits. The server can also have come back right after the bad answer, so the store asks a second time before it believes one. An error like 500 gets five tries in about three minutes. A conversion that needs more than 60 seconds for a piece gets five too.
- If the folder of the downloads is gone, the queue stops and no title fails. The store does not make that folder again, because it was on a disk that is not there.
- An original goes on with `Range`. If its date or its length has changed on the server, it starts again, with its tracks and pictures. The disk has to have every 64 MB before the next ones come. After a start of the app the last 64 MB of an unfinished file load again, because a power cut can leave garbage there.
- A conversion uses the same HLS list as the player. The list names every piece before the server makes the first one, so a conversion can go on with the piece that is missing. The first piece after a break has up to 9 seconds of sound from before its start. That is why the piece before it is asked for again and thrown away. If the sound of a film is longer than its pictures, the server has no last piece and sends one from before instead. `first_picture` finds it by its time, and it is left out.
- 1 GB of the disk always stays free. A disk with FAT32 takes no file over 4 GB, and such a title fails with that reason.
- A show with `keep` has its next episodes here. `refill` takes away the ones that were watched since they came, on any device, and adds new ones.
- What the user watches without the server waits in `offline/` in the folder of the settings, with the time and with what the server had said before. `send_marks` asks the server for each title. If another device was there later, by the clock of the server, its position counts. The server notes the time when a title starts, and the store when it ends. So if a film runs on the TV from 18:00 to 20:00 and somebody watches a minute of it here at 18:36, the position from here wins.
- `title.json` has no token and no address with one.

`src/offline.rs` shows them and sends the marks.

- If the server is not there and the account has downloads, the app goes on with those, at the start or later. `Offline::has_lost` decides it for the start, the pages and the marks. A proxy says it with 502 to 504 or 520 to 530. After most other errors the app first asks for the id of the server, because the sign-in page of a hotel or the router of another network can have answered. A server that took too long for one page is still there. `Desktop::is_away` says what the app thinks now. `Client::set_away` makes every request fail at once, because otherwise each page would wait for the time limit. The app asks after 10, 30 and then every 60 seconds with `Client::probe`, and at once when its live connection is there again. When the server is back, the marks go out before the pages load. At the start Home does not wait for them, and loads again when they have arrived. A mark that the server refuses and a disk that is gone do not keep the app without the server, see `Offline::meet`.
- `offline::page` makes Home and the pages of titles from the store. `Client::fetch` takes the pictures from it when the server does not answer. Menus have only what works without the server.
- `PlaybackSession` plays the file if the title is here, unless the user wants another version, quality or track that only the server has. A SyncPlay group always plays from the server. If the file does not play, the server converts the title. If the server goes away while a stream plays and the title is here, the session goes on with the file.
- The session holds the downloads only while one of them plays, and follows them with a `Watch` otherwise. So the user can move them to another folder while music from the server plays.
- mpv takes a read error for the end of a file. If a file ends early and its disk cannot be read, the title does not count as watched, and nothing else plays, see `is_cut_off`.
- For a title that plays from the disk, `Offline::follow` writes the position first and then tells the server like for a stream. If the server has it, the note goes. So a server that comes and goes during a film loses nothing.
- Two parts of the app must not have the downloads of an account open. `Closing::wait` waits until a video has let go of them.

`src/downloads.rs` has what the user sees of them. `src/downloads/desktop.rs` draws it for a desktop, `src/phone/downloads.rs` and `src/phone/takes.rs` for a phone, and `src/tv/download.rs` for a TV.

- The pages never ask the disk while they draw, because it can be slow. `Desktop::look` collects an `Overview` on another thread when something has changed: the mark of every title, the room, and the lines of the page.
- `Wanted` is what the dialog asks for, `Act` what can be done with a download, `Mark` how a title is marked. A button in the row of a title is only there while it has a mark.
- `refill` runs when a video has ended, when the next title plays, when the server has sent marks, and when the server is back. The episode that plays stays, see `set_playing`.
- If the user removes an episode that is not watched, or a season, `keep` ends for that show, because the next `refill` would load it again. A show with `keep` is always on the page, also without an episode, so that its switch is somewhere.
- `change_downloads` takes what a button asks for. Another thread does it, one change after the other, because the disk can be slow and the page has to go on drawing.
- `move_all` moves the downloads into another folder, title by title. It takes only what the store has made. A title that cannot move stays, and the others go on. A title that is whole here replaces one that has only begun over there.
- `download_folders_before` in the settings has every folder that can still have some of them. One leaves the list when all of it has moved. The start opens the downloads without a move, and `begin_downloads` goes on with it when Home is there. If a folder of the list is on a disk that is not connected, the rest moves when it is back.
- If the folder that the user has chosen is not there, `Downloads::gone` has its name. The app does not write anything there, and looks every 10 seconds whether it is back. Only the moment in which the user chooses a folder makes a new one.

## Playback never waits for JavaScript

- mpv decodes on its own threads. On Windows it renders into a child window. DirectComposition draws the controls above it so that sharing the app window includes the video. A black layered window behind it hides the desktop until mpv draws. On Linux, macOS and Android it renders frames that gpui draws.
- On Wayland an HDR video gets a surface of its own below the window, see `src/hdr.rs`. mpv writes PQ with the primaries of BT.2020 into DMA-BUFs with 10 bits per color, and the app passes them to the desktop with `wp_color_management_v1`, together with the light that the file names. The desktop fits that to the screen. The window above it is transparent and stays sRGB, so white in the controls is the white of the desktop, and mpv draws subtitles at 203 nits, which is the same white. The app asks the desktop again whenever the window comes to another monitor or the user switches HDR on or off. A change of size waits for the next picture of the window, or the desktop would show at the edges for a moment. Cinnamon puts its windows together in SDR and passes on the light of a video only if nothing lies above it, so there the video comes above the window for as long as the window shows nothing.
- The app looks at a playing video 60 times a second, at a paused one that nobody touches 10 times. `Video::is_still` decides. A song that plays while the app is not on the screen of a phone gets 10 rounds a second too. On Windows it stays at 30, because the window of the video follows the one of the app.
- mpv squeezes PGS and DVD subtitles into the video, which is wrong when a copy of a film leaves out its black bars. On Android the patched libmpv puts them where the disc has them. On the other systems mpv draws only in the part of the window that the whole picture of the disc would take, and `stretch-image-subs-to-screen` gives the subtitles all of that part.
- On a TV, and with "Video output" set on other devices, Android shows the video on a layer behind the window, which is transparent above it. The hardware decoder writes straight into that layer (`mediacodec_embed`), and the app draws the subtitles itself. It gets text from the property `sub-text/ass` and pictures from `sub-image`, a command that [a patch](../android/libmpv/sub-image.patch) adds to mpv. For styled text up to 1080p and videos that the decoder refuses, mpv draws on the layer with OpenGL ES (`gpu`), without HDR. The same goes for an interlaced video when "Deinterlacing" is on, and the decoder copies its frames into memory then, because mpv cannot change what is on the graphics chip. The decoder does not say that a frame is interlaced, so with "Auto" the app goes by what the server says about the video and tells mpv to deinterlace all of it. If that fails too, the CPU draws the frames. Android destroys the layer when the user leaves the app, so `Player::set_window` returns only after mpv has let go of it.
- The plugin engine has one thread at below normal priority. It starts when the first plugin is enabled and stops when the last is disabled.
- Events to plugins go through a bounded queue with `try_send`. A full queue drops the event. Position events are coalesced to one per second, latest wins.
- Every call into a plugin has a time budget and the engine has a memory limit. A plugin that exceeds its budget three times is disabled and reported.
- The app never blocks on an answer from a plugin. Plugins push UI trees and settings, and the app draws the last one it received.
- Work that needs exact timing is declared in advance. A plugin sends skip segments, and `jfc-core` performs the skip.

## Themes

Jellyfin themes are loaded from their own CSS. The cascade is: `src/look/web.css` with the rules of Jellyfin Web itself, enabled themes in order, plugin styles, QuickCSS.

- `src/look.rs` is what the pages draw with. A `Part` is something that Jellyfin Web has too, like `Part::Play` or `Part::CardText`. `Part::Play.on(el)` paints an element with what the theme sets for it and leaves everything else as the page has it.
- The rules of a theme name the page and the elements around a part. `src/look/parts.rs` has the whole path of each part from `html` down, with ids, classes and attributes. A value counts if it differs from what `web.css` alone gives.
- What only the app has takes a color of the palette: `ink`, `dim`, `accent`, `panel`, `line` and others. Each of these functions is told the color without a theme.
- Drawing code has no fixed colors. `src/look/fixed.rs` lists the exceptions with their reasons, like the black behind a video. A test fails for any other `rgb(0x..)`.
- `look::Computed` holds what a theme does to all parts. It is made once in the background, and again when the window or a color of the user changes. Until all style sheets of a new theme are there, the look from before stays.
- gpui draws a gradient of two colors. Any other ground becomes an SVG, which is drawn into a picture once. A large one is drawn small first, because a page with pictures and soft edges takes a second.
- `Styles::trial` makes the look of a theme that is not on, and `look::with` draws something with it. The small pages on the page of a theme do that.
- `after_click` in `src/styles.rs` says which themes are on after a click. The click and the small pages both ask it.
- A theme can have light menus on a dark page. Hold the value of `look::in_menu(true)` while you draw a menu that only has lines, then it stays light. What has more in it than lines gets the colors of the page.

gpui and its D3D11 renderer are patched in `vendor/` for effects stock gpui cannot draw. The wgpu renderer is patched there too, for video on Linux.

The CSS engine is based on the one in Equicord-2 (GPL-3.0).

## Photos

`src/photos.rs` has the viewer of every version. `facts` lists what the camera has written into a photo. A desktop and a phone show it on the page of the photo, and a TV in the viewer.

- The server reads the time in a photo as its own time and sends it in UTC. `taken` turns it back with the time zone of the device. A server that runs in UTC, as many containers do, gives other hours than the camera.
- The server has no field for the size of the file, so the app asks for the file and reads only the header with the length.
- The aperture comes as the exponent that the camera writes ("ApertureValue"), 4.97 for f/5.6. If a file has only the f-number, the server leaves it out.
- Another device can send everything with "Play on", not only what the player can play. `Sent` in `src/remote.rs` sorts it: photos open in the viewer, a book opens in the reader, and the rest goes to the player.

## Time of day

Every page takes the format from `clock_format`, which asks the system for 20:42 or 8:42 PM.

- Android has a setting for it. The app asks again each time it becomes visible.
- Windows has the short time format of the region settings.
- On Linux it is the time format of the locale, from `LC_ALL`, `LC_TIME` or `LANG`. The app reads it with `newlocale`, because `setlocale` would change the numbers of the whole process and libmpv needs those of "C". "C" itself and a locale that is not installed write 20:42. GNOME and Cinnamon have a switch of their own for their clock, which the app does not see.
- On macOS `NSDateFormatter` has the format of the current locale.

The app asks Linux and macOS once, when it starts. The tables of the administration, like "Activity" and "Logs", show the time as the server sends it, in UTC.

## Languages

[Translations](translations.md) says how to translate the app and how to write a text in the code.

- `jfc_text::set_language` takes the language of the settings, or the first language of the device that the app has. A language without a file falls back to its nearest relative: pt-PT to pt-BR, zh-HK to zh-TW, and the rest to English.
- `sys-locale` knows the languages of the device on Linux, Windows and macOS. On Linux they come from `LANGUAGE`, `LC_ALL`, `LC_MESSAGES` and `LANG`. In the locale "C" the app is English, and `LANGUAGE` does not count. gettext does the same. On Android the app asks `LocaleList`, which also has the language that the user has chosen for this app alone. It asks again when Android tells it about another configuration.
- `rust-i18n` builds the files into the program and holds the language of the process. gpui-component uses the same crate, so its own texts follow. `choose` also gives it the direction, left to right for every language so far. The keys that start with `gpui_component` are its texts in the languages that it does not have.
- A new language takes effect at once. `follow_language` loads the open page again, because some texts come with its content. The rows of a page keep their English names in `Content`, where the code and the cache look for them, and `row_title` translates them on the screen. Only the list of a tab, like "Episodes", has its translated name there.
- The clock follows the system and not the language, see above. A date format that the user has chosen stays. Without one, the date has the usual form of the language. `%m/%d/%Y` in a `settings.json` without a `language` counts as not chosen, because older versions wrote it into every file.
- Lists of the server, like genres and the names of audio tracks, come in the language of the server.

## Phones and tablets

- While a video or a song plays, the app has the sound, and `src/sound.rs` decides what happens when Android gives it to another app. A call pauses the video, and it goes on after the call when the user sees it again. A title that starts during the call waits too. The video stays paused if something else has paused it meanwhile, such as the sleep timer, and in a SyncPlay group until the user presses Play. Another player pauses it for good. What the user has paused stays paused. A message only makes the sound quieter for a moment, and Android does that by itself. A theme song asks for the sound too, but only for a short time, so the music of another app goes on after it.
- A long press on a card opens its menu, a right click with a mouse does the same, and so does Enter or the button of a gamepad when it is held. On a phone the menu is a sheet, see below. On a desktop `card_menu` makes it, also for the button with the three dots, which only appears under a mouse.
- The server can send another order of a row while a menu is open. The menu knows its title by the id and `place_of` finds it again. If the title is gone, the menu does nothing. `close_menu` closes the menu when the window gets another width or a row gets another length, because gpui-component draws a menu only over the card that it was opened on.
- A video and the theme of a title pause when the user leaves the app or the screen goes off, also when they were still loading. A video in a SyncPlay group stays paused until the user presses Play. On a phone the app counts as visible from onStart to onStop, so a video goes on under the notifications and beside another app. On a TV a lost focus pauses the video too. Music goes on.
- `PlaybackService` keeps the app and its network alive while a song or an audiobook is open, because Android 15 takes the network from an app that is not on the screen. It shows the song in a notification and on the lock screen, and takes the keys of a headset, a watch and a car. `src/playback.rs` decides what is news for the system, which counts the seconds itself. The keys arrive as the `MediaControlEvent` that the desktops use. The service stays while the song is paused, and swiping the notification away stops it. Headphones that are pulled out pause the song. `Sound::pauses_next` keeps a pause that comes between two songs for the next one, because mpv is paused there anyway.
- Only an app on the screen may start the service since Android 12. The app asks again every second until it may.
- When the user takes the app off the list of the last ones, the song and the process end. Android keeps a process with such a service, and the app cannot start in it a second time.
- The activity stays when the user turns the phone, and the page gets another width. `keep_place` keeps the card at its top, also on a page that the user comes back to. `close_menu` closes an open menu, and `videoSize` tells mpv the new size of the layer.
- `Desktop::typing` in `src/keys.rs` tells Android what the open field is for. The keyboard shows no suggestions for a password then and does not learn it, and an address gets the keyboard for addresses. The return key of a field with one line arrives as the key `enter`, so it does what it does on the desktop. The keyboard closes afterwards if no other field follows.
- Downloads that play without the server go on while another app is on the screen. `DownloadJob` holds the process and the network for that: a job of the user since Android 14, and a service of the type `dataSync` before. The transfer is the Rust code of all systems. `src/keeper.rs` looks once a second at what loads, shows it in the notification, and lets the queue wait for a network that costs nothing. Where the downloads may use every network, they wait for the server when there is none.
- The job can only start while the app is on the screen, so the app asks again every second until it runs. Android stops it without a network and starts it again. In a new process the app does not run, and the job ends at once. The downloads go on when the user opens the app.
- Downloads can be on an SD card or a USB drive, in the folder that `getExternalFilesDirs` gives the app. Android deletes it with the app. While they move, the setting offers no other place.
- Android downloads the files of the user itself, into its public folder Downloads. The token is in a header and never in the address. If the server redirects to another host, Android gets the address of that host and no header, because it would send the header along to every host. The app asks the server once for each file, so it stops at the first title when the server is out of reach. Before Android 10 this needs a permission that the app does not ask for, so the buttons are not there.
- For an upload the app opens the file picker of Android. `GpuiPathPicker` comes from `vendor/gpui-mobile`, like `GpuiInputActivity`, and is an activity of its own. It copies the file into the cache of the app, because an address of Android is no path, and `Picked` in `src/manage.rs` deletes the copy when the upload is over. `forget_picked` deletes the ones that nobody has taken, like after the end of the app, at the next start.
- A link opens in the browser of the device. `has_browser` is false on most TVs, and then the app shows no links to the web and offers no sign-in with a browser. `ask_system` asks Android again each time the app becomes visible.
- Android must not make a second activity in the same process, because the app cannot start twice. `configChanges` in the manifest names everything that would do it. `assetsPaths` is the change between gestures and three buttons, and the one of the system colors.
- Nobody can put files into the folders of the app. The buttons that open a folder are only on the desktop.
- Android has no "Passthrough" and no "Exclusive mode" in the settings. The FFmpeg in the app has no muxer for S/PDIF, so with passthrough a film would stop at its first picture. mpv's drivers for Android open the sound device in shared mode, whatever the option says.

### Pages of a phone

`src/phone` draws the pages and the player of phones and tablets. Loading, `Page`, `Content` and the actions are the same as on the desktop.

- `src/phone/frame.rs` has the frame. The five places stand at the bottom, and at the left side from a width of 600 dp on. Live TV is only there if the server has it.
- `Frame::left` keeps the page and the history of every place. `take_view` names the pages that also keep how far they are scrolled. The pages of plugins are not among them and start at the top again. A tap on another place shows it as the user has left it. `Desktop::go` with the first page of a place, for a key or a command of another device, opens that first page. Back on the first page of a place goes to Home, and on Home the app goes to the background.
- A tap on the open place goes to the top of its first page. If that page is empty or had an error, the app asks the server again.
- The places are not there until the first answer of the server says whether it has Live TV. A place that comes later would move the others under a finger.
- `phone_page` names the pages that have a form for a phone. A form returns a `PhonePage` with its line at the top. It scrolls with `Desktop::scroll`, leaves `Screen::room` free above and `Screen::end` below. The other pages show the form of the desktop in the frame, with a line that has their name. Next to the places at the left side they end above the line of the system.
- The line at the top moves away with the page and comes back with the first move up. It never rests half way.
- `Screen::page` is where a page is. A page that needs its width asks `page_width`, because the window is wider.
- `src/phone/card.rs` has the cards and the rows. A row has only the cards on the screen and three more on both sides, and rows more than 0.6 screens away have none. Home knows the height of every row from `Shelf::height`, so it knows which rows these are before it draws them. gpui keeps every picture that it has decoded, so `Drawn` notes when a card or a line was last on the screen, and `phone_drop_far` drops the oldest ones above 150.
- `src/phone/title.rs` has the page of a film, a show, a season, an episode, a person and a collection. The picture is behind the status bar, and `Line::ground` brings the color of the page behind the line when the name of the title reaches it. `src/phone/facts.rs` has the facts and the text, and `src/phone/tracks.rs` the version, the audio and the subtitles.
- `phone_fill_title` changes an answer of the server before the page gets it. It adds the people as the row "Cast & Crew", and it keeps the episodes of the season that the user has opened, which the answer does not have. `phone_load_season` in `src/phone/episodes.rs` then asks for that season again. The specials are the last button.
- The row "Extras" has the videos of the server. The button for the trailer plays the only one that is there, so with others on the web the row also has the card "Trailers", which opens the page with all of them.
- A genre, a studio or a tag opens the library that the title is in. The app asks the server for the folders above the title to find it.
- A season can have hundreds of episodes and a person hundreds of titles. Only the lines close to the screen are built, by the place that their part of the page had in the last frame. When the phone turns or the status bar goes away, `phone_keep_part` waits for the new heights and moves the page so that the same part is at the top. What it needs for that is in `View`, so it also works when the phone turns on the next page and the user comes back.
- `src/phone/library.rs` draws a library. `Form::of` says if its titles are cards, lines with descriptions, songs or names, and `Screen::cells` how many stand next to each other. Suggestions, upcoming episodes and the favorites have rows like Home, through `phone_home_rows`.
- The favorites of a phone come by kind. Every row is a request of its own, as in a search, and `tv_more_results` loads the next titles of a row when the user comes close to its end, up to the last one.
- The column with the letters is one slider, `src/phone/letters.rs`. The list goes to a letter when the finger stays on it for 90 ms, so a quick slide does not ask the server for every letter in between. While the finger is there the column does not move, although the page below it does. The line at the top stays away after such a jump, because it would cover the first titles.
- The sheet for the sorting and the filters changes the page at every tap (`src/phone/filters.rs`). It asks the server for the genres, years and so on when it opens, and keeps them until another library or tab is open.
- `Frame::is_choosing` is on between "Select" and the first title. From then on `selected_items` says that the user selects.
- `src/phone/playlists.rs` has the playlists. While a playlist is edited, a finger on the handle carries its title. The page shows the new order at once, and the server gets the changes one after the other, because the place of an entry counts on the ones before. `Editing::is_busy` holds the quiet refresh back until all of them are there. After that the page asks for the order that the server has, also when a change has failed. "Move up", "Move down" and "Remove from playlist" go the same way on every version, through `phone_step_entry`. An answer that was on its way before the last change can have the old order. `Live::keep_edited` keeps the titles of the page then and asks again at once, on a desktop and a TV too.
- Every menu, list and question is a sheet, `phone_panel` in `src/phone/sheet.rs`. The player and the pages have the same one, and `Drawer` follows the finger that pulls it down. `src/phone/dialog.rs` puts the dialogs of `media_dialog` and of plugins into it. Those without a form for a phone keep their usual one inside. A sheet with a field for text is in `phone_has_field` and leaves its fingers to gpui, because the field needs the long press. After a throw gpui goes on with the scroll, and the next tap would only end it, so a sheet calls `stop_touch_momentum`.
- The bars above the places are in `src/phone/bars.rs`: the message, the SyncPlay group, the other device and the song. `Desktop::tell` is for a message that is no error, which goes away after 5 seconds. An error stays until a tap. An open sheet and the page of the remote control cover that place, so they have the message then. An open keyboard has it above itself, but not on a phone on its side, where only the field has room.
- A song stops when a finger pulls its bar down. For a keyboard and a screen reader the page of the song has "Stop" too, behind the three dots, or in the queue when there are no dots.
- A finger needs 48 x 48 dp. The lower 4 dp of a picture that plays belong to the words below it, because the words alone are not high enough.
- The status bar and the line of the system are visible over the pages and the page of a song. Over a photo and a book they come and go with the buttons. The player and the screensaver hide them, and a phone on its side hides the status bar. `phone_system_bars` decides that. Android tells a NativeActivity nothing when a bar or the keyboard comes or goes, so `MainActivity` listens and calls `insets_changed`.
- The keyboard is not a part of `safe_area`. It is in `WindowInsets::ime`. A page ends above it, a sheet stands on it, and the places are not there while it is open.
- `src/phone/downloads.rs` has the page with the downloads. Its lines are the ones of `Shown`, with room for two buttons, and the rest is in the menu of the download. A line that is more than one screen away is only as high as it was in the last frame. That menu, the dialog and the question at the end are sheets in `src/phone/takes.rs`. A test fails when something that `Line::acts` has is neither a button nor in the menu.
- A list of the dialog is a sheet over it, `Sheet::Wanted`, and leads back. The buttons of the dialog stand below its lines, in `phone_sheet_foot`, so they are in view on a phone on its side too.
- A collection and an artist have "Download" only on a TV. `media_actions` offers nothing on their pages, and a card of them has no menu and cannot be selected.
- While a title loads, a bar above the places says which one and how far it is. The page with the downloads does not have it. The button on the page of a title and the line "Downloads" in the menu of a card open the menu of its download.
- Without the server the places are Home, Downloads and Account. Downloads stands where the libraries are and has the page `Page::Libraries`, which draws the downloads then. If the server comes back while that page is open, `phone_follow_server` makes it `Page::Downloads`, so the list stays and the libraries are one page back. A page that was opened from that list leads back to it too. The line with "Try again" scrolls with the first page of both places. `works_without_server` in account.rs names the lines of the account that stay.
- A theme paints these pages through `look::Part`, as on a desktop. `phone_look` in `src/phone/parts.rs` has the colors for what lies on the page, on a sheet or on the page of a song. The root element has the class `layout-mobile`.
- `src/phone/sign_in.rs` has the page to sign in, which has no frame. `Step` is what it asks for. A code, a PIN and a start with a saved account come before that, because `Desktop` knows them already. The address goes to the server first, and the page for the name and the password shows the name that the server has given itself. If the server does not take a saved account any more, that page opens with the name in it.
- A field for text is `phone_field`. When the keyboard opens over it, the page scrolls until the field, its name and its button are in view. A phone on its side has almost no room above the keyboard, so forms and sheets put their fields and the button into one line when `Screen::is_low` says so.
- `PLACES` in `src/phone/settings.rs` puts every setting of the desktop into a group. A test fails for a setting that is in none. What the user has opened on the pages with settings, themes and plugins is in `Opened`. It stays with the page in the history, and Back closes it step by step. From a width of 600 dp on the groups stand beside the lines.
- `src/phone/choices.rs` has the lines of these pages. A line is a switch, or it opens a page, a list of values, a field or colors. The last three are sheets. A long press on a setting of a plugin sets it back.
- `src/phone/admin.rs` has the administration. "Overview" shows what plays, the scan and a line for every section of `SECTIONS` in `src/admin.rs`, and a test fails when one has no line. Sections that belong together are one page with small buttons at its top. What plays, the sessions and the tasks ask the server again every 10 seconds, like on a TV.
- `src/phone/server.rs` has the forms of the administration. `fields_of` in `src/admin.rs` says which fields a section has, and `src/phone/names.rs` has their names, their groups and the values of the ones with a fixed list. A test compares the two. A field that only the server knows, like one of a plugin, gets its name from `plain`. `Shape` says how a value stands in a field for text: a list has one entry in each line, and what is neither a list nor a text is JSON. An empty list is JSON too, unless `has_texts` in `names.rs` knows the field, because nobody can see what belongs into it.
- `src/phone/metadata.rs` has the form for metadata, and `src/phone/edit.rs` has images, subtitles, lyrics and "Identify". They search and save with the functions of `src/tv/edit.rs`, `src/metadata.rs`, `src/images.rs`, `src/subtitles.rs` and `src/lyrics.rs`, which the TV and the desktop use too.
- The lines, fields and sheets of all these pages are in `src/phone/form.rs`. `Form` keeps the texts while the page is open, also when the phone turns. A new answer of the server ends them, except what the user has changed since the form was sent. `phone_new_form` compares the two. `phone_form_page` puts the button that saves below the page, and into the line at the top on a phone on its side. `phone_asks_to_leave` asks before Back, "Refresh", a tap on a place or another page would lose a change.
- `Sheet::Paper` is a list, a question or fields. A list is made again for every frame, so it closes when the device or the task that it is about is gone. `phone_ask` is the question before something that nobody can take back. Its first answer changes nothing.
- `NOT_ON_PHONES` in `src/settings.rs` has the settings that do nothing on a phone. The profile keeps their values.

### Music, photos and books on a phone

- `src/phone/music.rs` has the pages of an album, an artist, a song, an audiobook and a book. An album can have hundreds of songs, so only the lines close to the screen are there. `phone_hold_place` keeps the part at the upper end of the page when somebody turns the phone.
- A tap on a song plays it and everything after it in its list, on every page. `tv_play_from` does that for a TV too. In a library of songs it adds the ones that are not here yet, up to 1,000.
- `src/phone/song.rs` is the page of the song that plays. `Screen::song` says where everything is. The lyrics take the place of the cover for every song that has some. `Video::follow_lyrics` moves them to the line that is sung, and waits 5 seconds after a finger has moved them. The color at the upper end is the average of the cover, darker.
- An audiobook, and a song with chapters, has the name of the chapter there with arrows to the ones before and after it. The buttons at the bottom are in `SONG` and `BOOK`. Everything else that the player can do is behind "More", from the same `Video::hidden` as on the desktop.
- The lists over that page are the sheets of the player. Other sheets can lie over a song, a photo and a book too, but not over a video. `phone_cover` says what covers the page, and an open sheet closes when that changes.
- `src/phone/photos.rs` draws an album and a library with photos as squares, at least three in a line. Albums and videos have their names on them. If the first part of a library has no photo, `has_photos` asks for their number, so that it has squares from the start. A library loads its photos while it moves, with the lines of `src/grid.rs`. `photos::facts` lists what the camera has written, in the sheet "Details" and on the page of a photo.
- In the viewer a finger moves the photo with the ones beside it. It goes on when the finger was far enough or fast enough, see `step`. A tap hides the buttons, and waits a moment because a second one makes the photo larger.
- `src/phone/reader.rs` draws the reader. A tap at a side turns the page and one in the middle shows and hides the two lines. The text is always between the lines, so it does not move when they come and go. Until a finger moves the text, `whole_lines` in `src/reader.rs` leaves out the lines that are cut at the ends of the page, and the next page starts with them.

### Live TV on a phone

- The channels, the guide, the recordings and the schedule are tabs in `src/phone/live.rs`. Each is a `Page` of its own, and a tab puts it into the place of the one before without an entry in the history. So Back leads to Home from all of them, and the place keeps the one that was open.
- `src/phone/guide.rs` only draws the guide. `src/tv/guide.rs` knows the programs, asks for them in parts and goes on with the time, see [TV](#tv). `tv_guide_show_rows` tells it which rows are on the screen, and `tv_guide_slots` gives the boxes of a row. `has_long_guide` is true for both versions. The desktop has a guide in pages of 12 channels.
- An upright phone has a list. Each channel shows the program at the chosen time and the next one, and half a row is as high as a finger needs it. From a width of 600 dp on it is a grid. `Board` gives it a whole number of half hours.
- The times stay below the line at the top while the page moves. `phone_line_settled` says where that line is before the frame draws it.
- A box of the grid is narrower than 48 dp if its program takes ten minutes or less. The name of the channel opens all its programs in lines of the full height.
- `src/phone/program.rs` has the sheets of a channel and of a program. `Show::orders` in `src/tv/timers.rs` says what can be done with a program, and `tv_order` sends it. A phone then shows a message, because the open page can be one without a mark for it.
- `Page::Timers` loads the planned recordings and the series for a phone, because `src/phone/schedule.rs` has both on one page. It builds only the lines close to the screen. One series can plan hundreds of recordings.

### Player of a phone

- `Screen` in `src/phone/player.rs` has the place and the size of everything, in dp. A tablet has other sizes, and a screen on its side has other places. The edges that the camera and the system need come from `Window::insets`.
- The menus, their values and what a button does are the ones of `src/player.rs`. A test fails when a button or a menu of the desktop has no place on a phone.
- `phone_touches` takes every finger on the player, so gpui makes no click and no scroll of it. `src/phone/touch.rs` decides what the finger does. A tap waits 300 ms for a second one before it shows or hides the controls. When there is a button below the tap, the app sends a click there, so a slide can start on a button too. A button wins over the seek bar where both are. A second finger ends what the first one does. Only a list that scrolls gets its fingers from gpui.
- A slide starts after 12 dp, and not closer than 24 dp to an edge, where the system has its own gestures. The brightness is the one of the window. `Controls` gives it back with the rotation when the player closes. The volume is the one of the phone, and mpv makes the sound louder above its end.
- On an upright phone mpv draws only the picture, `Video::stage`. The app puts it into the window and moves it up when a list opens. A video layer behind the window moves the same way.
- mpv draws below everything else. So the app draws the words of an upright video itself, and the words above the controls. Styled text and picture subtitles stay with mpv. The size that mpv gives the words belongs to the height of the screen, so on its side it gets a factor for text, and none for pictures. The factor of a plugin comes on top of that.
- The button that turns the screen is there only while the rotation of the phone is locked. The app asks for that once a second, because the user can change it over the video. Many tablets do not turn for an app and only give it a smaller window. `MainActivity.turn` sees that after a second and takes the turn back, and the button goes away. It is there again on a screen with another width, because a foldable phone has two.
- The player leaves room for the camera and the round corners.

## Player

`src/player.rs` is the player of every version. It has the menus, the list behind the three dots, the buttons that move in the video, and what a key does. `src/tv/player.rs` draws it for a remote and holds what only a TV needs, and `src/phone/player.rs` draws it for a finger.

- -10, +30, the arrow keys and the buttons for chapters change `Video::target`, and the bar shows that position at once. The video follows when no other press comes. Home, End, the digits and a click on the bar move the video at once. -10, +30 and the arrow keys stop 5 seconds before the end, in a short video 1% of its length, because the next title would start there. A target that is already behind that point stays where it is, and a chapter can start there. While a key is down, `Video::follow_key` moves the target on, and the preview picture shows it. The pace depends on the time and on the length of the video, never on the repeats, because every system sends them at another speed.
- The list of a converted video goes on to the end of its longest track. If the sound is longer than the pictures, the server has no last piece and sends an earlier one. The player ends the video when it jumps back in its last 10 seconds, see `starts_again`.
- `Video::marks` has the favorites that have changed since the queue was made. The titles of a queue are as old as the page that it comes from.
- Only videos count for "Stops when nobody has pressed a button". Songs and audiobooks do not.
- `Video::confirm` is what Enter, the space bar and OK of a gamepad do. They skip a segment or play the next episode while the app offers that, and pause otherwise. In the first 0.7 seconds of an offer they pause, because the press was not meant for it, and after a pause they go on. K and a click on the video only pause. `Video::held` is the key that is down. Some systems send a held key again without saying so, and it has to count once.
- While the controls are on the screen, `Video::cover` moves the subtitles away from them. The app moves the subtitles that it draws itself, and mpv gets a new place for the others. A plugin that sets `sub-pos` loses its value when the controls come or go. If the user has a file for mpv, that file decides alone.
- `src/words.rs` has the style of the words that the app draws itself, on a phone and on a TV with "Video output" straight to the screen. mpv gives the text of a line with the tags of ASS, and FFmpeg makes such tags from the other formats. The app takes bold, italics, underlined, struck out, the color and the top of the picture from them, and leaves everything else out.
- `Video::choices` has the lines of every menu, each with a name and a value. `track_lines` names the tracks and `version_labels` the versions, also on the page of a title. A menu opens at the line that is on.
- A fact is on the screen once. The desktop shows elapsed and remaining time at the ends of the seek bar or elapsed and total time beside the buttons. The chapter above the bar comes without a time. The page of a song has its name, so the upper bar leaves it out, except in a high window with lyrics.
- A button that cannot do anything for a title is not there. On the desktop, `player_controls` sets the order and visibility of the left buttons and "Ends at". While "Ends at" is at the top, it keeps its place in the saved order. Phones and tablets have no volume, mute button and sleep timer, see `NOT_ON_PHONES`. When the row is too narrow for the rest, audio, subtitles and what is on stay, and the others go behind the three dots. A test fails when a menu has no button.

## TV

On Android TV and Fire TV the app draws its own pages, from `src/tv`. Everywhere else `is_tv()` is false and that folder does nothing.

- Loading, `Page`, `Content` and the actions are the same as on the desktop. The files in `src/tv` draw a page and decide where a key leads.
- `Desktop::tv_form` names the pages that have a TV form. The others show their usual form inside the TV frame, which is the menu at the left and the clock. The forms for the metadata of a title are among them.
- On a page with a TV form the selection is an index in `Place`, and the history keeps it with the page. On the others it is still the position of the pointer, see `src/keys.rs`.
- An answer of the server must not move the selection. `tv_keep_rows` finds the selected title in the new rows by its id, and the menu and the lists at the side keep the name of the selected line. Only at the start of the page it goes to a new row above, which would be out of sight otherwise. The first selection is never a button that marks or deletes a title, because a second OK can arrive before the user has seen the page.
- Sometimes the selection has to move without a key: the selected line is gone, or a list or other lines have opened. `Tv::moved_at` notes when that was, and for 0.7 seconds `Tv::is_late` ignores an OK, because the user meant it for the line before. Any other key ends that.
- Sizes are pixels of a 1920x1080 screen. `u` turns them into rem.
- A theme paints these pages through `look::Part`, as on a desktop. `Paint` in `src/tv/mod.rs` has the colors for what lies on the page, on a list or on a video, and `Finishes` in `src/tv/card.rs` has the ones of the cards. `src/look/selection.rs` works out the color of what is selected, which stands out from everything around it by 3 to 1. Margins and sizes of a theme do not count here. The root element has the class `layout-tv`.
- The app draws everything on one thread, and TV boxes have slow processors. `tv_part` draws a part of the page again only when its key has changed, so the key has to contain everything that the part shows. A row of cards is one part.
- A library loads 100 titles at a time around the selection and keeps up to 600 of them.
- Home starts with the first row of the profile that is not "My Media", because the film that is selected there fills the top of the page. `libraries_second` puts the libraries after it.
- During SyncPlay the frame shows the name of the group on every page, and the menu has an entry for it. A message goes away by itself, and `Tv::message` keeps the last one for the list of the account.
- The page of a title is in `title.rs`. Until the server answers it shows what the list knew about the title, so the user can press Play at once. The episodes of the open season are a row of `Content` that only a TV has.
- The logo of a film, show or season stands in place of its name. It ends where the name would end, so nothing moves when it arrives. Up from the buttons selects the description. OK opens all of it, with the directors, studios, genres and tags.
- `has_mark` says for every version which titles can be marked as watched. The server ignores that for albums and for playlists with songs.
- A button that cannot do anything for a title is not there. A TV has links only if it has a browser, and it cannot save files into a folder.
- `actions.rs` has the menu of a card, with the actions that `media_actions` and `manage_actions` give the desktop. It opens when OK is down for half a second, so a card with a menu opens when the user lets go of the key, and any other one at once. Time in which the app stands still does not count, because it reads only afterwards that the key is up. The menu knows its title by the id and closes when the title is gone. After "Move up" and "Move down" it stays open.
- `edit.rs` has the pages that identify a title and change its images, subtitles and lyrics. The requests are in `manage.rs`, `images.rs`, `subtitles.rs` and `lyrics.rs`, and the desktop sends the same ones. A page searches as soon as it is open, and the buttons above its lists ask the providers again. The search runs in `Tv::part`, so a new one ends the one before, and the user can save or delete something meanwhile. `Tv::saved` has the message for when the server is done. Uploading a file and the form with all fields are only on the other devices.
- A book lies over its page. `tv_reader_key` in `src/tv/reader.rs` decides what a key does there, and `src/reader.rs` loads books, turns pages and saves for every version. The size of the letters is one setting for all devices, and a TV draws 18 as 38 pixels.
- `whole_lines` finds the lines of a book that the upper or the lower edge of the page would cut. A TV paints over them, and the next page starts with them. Up from the buttons below the text selects a link in it, with the pointer as on a page without a form for a TV.
- A comic with upright pages opens with two of them on a TV and with one everywhere else, until the user chooses. `save_look` writes only the value that the user has changed, because the direction of a comic says nothing about the number of pages.
- A library can also be a list with descriptions. That is the same grid with one column, and `detail.rs` draws the text next to the picture.
- `songs.rs` draws the lines of songs on the page of an album and of a playlist with songs, and in the tab "Songs". On a page they are one `Shelf` with `lines`, in the tab they are the grid with one column. OK on a song plays it at once, with everything after it in its list. A library can have more songs than the page, so `PlaybackSession::extend` adds the others to the queue in the background, up to 1000.
- The tab "Songs" sorts by name, but `nameLessThan` compares the names that start with the number of the song. So a letter looks at a few songs until it finds the first one with it, see `count_before`.
- "Show as a grid" for songs is `covers` in the view of the library. `list` is what the desktop has for the same tab.
- A library with photos starts with its albums, then come the photos that are in no album, in `src/tv/photos.rs`. The server sorts the folders to the top, and `Content::albums` says how many there are, because an album and a photo have cards of other sizes. A library of home videos without photos keeps the usual grid. The copy on the disk has the number too, because the first photo can come behind the part that is stored. Photos have no names there, and videos between them do.
- One photo has no page on a TV. The viewer has everything instead, and `tv_photo_key` decides what a key does there: turn, open the line of buttons, or move a photo that is larger than the screen. While a photo is open, the app does not draw the page below it. A command from another device or from a plugin has only the id of a photo. `take` opens the viewer then, over the page that was open before.
- A TV has no bar for the music or for another device that plays. `playing.rs` puts the song next to the clock on every page, and a SyncPlay group comes before it. The menu opens on the song, above the entries that scroll, and OK leads back to its page. For another device OK opens a list with everything that `target_bar` has on a desktop. `Target` changes its own copy of what the device plays when a command is sent, because the device reports it a second later.
- `playing.rs` also says what the player shows for a song and for an audiobook. The page of an audiobook has the name of the chapter in large letters. `sorted` puts the lines behind the three dots in their order, and "Stop the music" is there because nothing else ends it.
- "Live TV" opens the guide, in `guide.rs`. The selection there is a channel and a time, and the program that has this time is the selected one. So a late answer cannot move it. Without a key the time follows the clock. In some languages the filters above it are too long for the place beside the picture. `tv_guide_squeeze` moves them closer together then.
- The guide loads its channels like the titles of a library, and their programs in parts of six hours for the rows on the screen. With a kind of programs like "Sports" it loads a day for all channels at once, because the server cannot say which channels have such programs, and shows the channels that have one on the screen. The next day comes before this one ends. Keys ask for it, and so does `follow_guide` once a minute, because the time goes on without a key too.
- `timers.rs` has the list for a program, which opens for a later program or when OK is held, and the planned recordings. The channels, the recordings and the planned ones use the grid of a library. When the server says that a recording was planned or canceled, the open page of these is asked for again.
- `tv_order` sends the orders to record or to cancel one after the other and does not wait for the page. `record_program` first asks the server for the program and leaves alone what is planned already, because the server would record a series twice.
- The lines of a list come before the text above them. A large interface shows less of the text, and a program then has a line "Description" that opens all of it.
- The settings, the themes and the plugins are one page in `settings.rs`: groups at the left, lines at the right. An `Entry` from `entry.rs` is a line and says what OK does with it. The page to sign in uses the same entries.
- `admin.rs` has the administration of the server: what plays now, the server, its tasks and the activity. They are sections of `Page::Admin` and have the form of the settings. `Side` says which groups a page has. The other sections need a keyboard, and a sentence below the groups says where they are. `Entry` with `What::Own` is a line that draws itself, like the one with a picture and a bar.
- The server sends no message when a device pauses or a task ends. So `Live::grow_old` asks for an open page of the administration again two seconds after it was loaded and then every ten seconds, but not while something covers it.
- `Line::choice` is one value of a setting. OK on the value that is set only closes the list. `with_own` adds that value if the list does not have it.
- Only whole lines are on the screen. `shown` picks them and keeps the selected one in the middle.
- The keyboard of a TV lies over the lower half of the page and the window keeps its size, so `tv_end` ends the lines above it. The button of the keyboard that goes on arrives as the key `enter`, and `tv_typed` runs what belongs to the field.
- The first results for a new word move the selection back to the field, because nobody has seen the new titles yet.
- On the page to sign in, the name, the password and the PIN belong to one server. They are gone when the user selects another server or opens the keyboard for the address.
- A question like "Sign out?" is a list at the side that starts on the line that changes nothing.
- `download.rs` has the page "Downloads" and the lists that ask what to take along. The logic is the one of the desktop in `src/downloads.rs`.
- When the menu has many entries, `step` moves them closer together before it has to scroll.
- `Osd` holds what only the player of a TV needs, such as the selected button.
- `tv_player_tick` runs after every key press and in between. It hides the bar, moves the video after the user has let go of the key, and asks for a new frame only if `osd_shown` has changed. Something new on the screen has to be in `osd_shown`, or it appears too late. Without the bar the app draws nothing over the video, except for its own subtitles.
- No theme can put a blur behind the controls. On Android the app cannot read the video behind its window, and reading it back would end HDR.

## Plugins

A plugin is a folder with a `manifest.json` and an `index.ts` or `index.js`.

```json
{
    "id": "sleep-timer",
    "name": "Sleep Timer",
    "version": "1.0.0",
    "author": "you",
    "description": "Pauses playback after a delay",
    "main": "index.ts",
    "permissions": ["player", "ui", "net:api.example.com"],
    "settings": [
        { "key": "minutes", "type": "number", "label": "Minutes", "default": 30, "min": 1, "max": 240 }
    ]
}
```

Permissions are `library` (read the server), `library:write`, `player`, `ui`, `styles`, `notifications`, `discord` and `net:<host>`. A plugin never receives the access token. Library requests go through the app, which adds it. There is no file system or process access.
