//! Where every part of the app is in the web page of Jellyfin. The rules of a theme name pages, ids and attributes, so a
//! part gets the whole path from `html` down.

/// The form of the device. A theme tells them apart by a class of `html`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Desktop,
    Tv,
    Phone,
}

/// The pages on which a theme may give cards and headings another look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Place {
    #[default]
    Home,
    Library,
    Title,
    Search,
    /// The page before anybody has signed in. It only has a ground of its own.
    SignIn,
}

impl Place {
    /// The pages with cards and headings.
    pub const ALL: [Self; 4] = [Self::Home, Self::Library, Self::Title, Self::Search];
    /// The pages with a ground.
    pub const PAGES: [Self; 5] = [Self::Home, Self::Library, Self::Title, Self::Search, Self::SignIn];
}

/// What the pointer or the remote does to a part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Touch {
    #[default]
    None,
    /// The pointer is on it.
    Hover,
    /// It is selected with a remote, a gamepad or the keyboard.
    Selected,
}

impl Touch {
    pub const ALL: [Self; 3] = [Self::None, Self::Hover, Self::Selected];
}

/// One line of the table.
pub struct Row {
    /// The nodes from `body` down, see [`nodes`]. After a `|` comes another element that a theme can give the ground, the
    /// border and the corners of the part.
    pub path: &'static str,
    /// The nodes in it that hold its text or its sign, which have a color of their own in many themes.
    pub leaf: &'static str,
    /// The part behind it, `None` for the page.
    pub over: Option<Part>,
    /// The color of its text without a theme.
    pub ink: Words,
    /// Its ground without a theme.
    pub ground: Fill,
}

/// The text that a part has without a theme, and what it follows if a theme says nothing about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Words {
    Ink(u32),
    /// The less important lines.
    Dim(u32),
    /// Words on the accent color, or on a picture.
    White,
}

/// The ground that a part has without a theme, and what it follows if a theme says nothing about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Clear,
    Accent(u32),
    /// What lies over the page, like a dialog.
    Panel(u32),
    /// What can be pressed or typed in.
    Raise(u32),
    /// The same with every theme that says nothing about it, as RGBA.
    Fixed(u32),
}

macro_rules! parts {
    ($($(#[$text:meta])* $name:ident: $path:literal, $leaf:literal, $over:expr, $ink:ident$(($shade:literal))? on $ground:ident$(($tone:literal))?;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Part {
            $($(#[$text])* $name,)+
        }

        impl Part {
            pub const ALL: &[Self] = &[$(Self::$name),+];

            pub fn row(self) -> &'static Row {
                use Part::*;
                static ROWS: &[Row] = &[
                    $(Row { path: $path, leaf: $leaf, over: $over, ink: Words::$ink$(($shade))?, ground: Fill::$ground$(($tone))? }),+
                ];
                &ROWS[self as usize]
            }
        }
    };
}

parts! {
    /// What is on the page and in no other part.
    Page: "{place}", "", None, Ink(0xf6f6f6) on Clear;
    Header: "{header}", "", None, Ink(0xf6f6f6) on Panel(0x080808);
    /// The ground behind the round buttons at the right.
    HeaderButtons: "{header} div.flex.align-items-center.flex-grow.headerTop@0/2 div.headerRight@1/3", "", Some(Header), Ink(0xf6f6f6) on Clear;
    HeaderButton: "{header} div.flex.align-items-center.flex-grow.headerTop@0/2 div.headerRight@1/3 *button.headerButton.headerButtonRight.headerSearchButton.paper-icon-button-light[type=button][is=paper-icon-button-light]@5/7", "span.material-icons.search", Some(HeaderButtons), Ink(0xf6f6f6) on Clear;
    /// The name of the page in the header.
    HeaderTitle: "{header} div.flex.align-items-center.flex-grow.headerTop@0/2 div.headerLeft@0/3 h3.pageTitle@3/4", "", Some(Header), Ink(0xf6f6f6) on Clear;
    /// The sign of the app in the header.
    Logo: "{header} div.flex.align-items-center.flex-grow.headerTop@0/2 div.headerLeft@0/3 h3.pageTitle.pageTitleWithLogo.pageTitleWithDefaultLogo@3/4", "", Some(Header), Ink(0xf6f6f6) on Clear;
    /// The ground behind all tabs of the header.
    Tabs: "{header} div.headerTabs.sectionTabs@1/2 | {tabs}", "", Some(Header), Ink(0xf6f6f6) on Clear;
    Tab: "{tabs} *button.emby-tab-button.emby-button[type=button][is=emby-button][data-index=1]@1/2", "div.emby-button-foreground", Some(Tabs), Ink(0xf6f6f6) on Clear;
    TabOn: "{tabs} *button.emby-tab-button.emby-button.emby-tab-button-active[type=button][is=emby-button][data-index=0]@0/2", "div.emby-button-foreground", Some(Tabs), White on Raise(0x404040);
    /// The heading of a row.
    Heading: "{place} {shelf} h2.sectionTitle.sectionTitle-cards.padded-left@0/3", "", None, Ink(0xf6f6f6) on Clear;
    /// One of the two arrows that move a row.
    Arrow: "{place} {shelf} div.emby-scrollbuttons[is=emby-scrollbuttons]@1/3 *button.emby-scrollbuttons-button.paper-icon-button-light[is=paper-icon-button-light][type=button]@1/2", "span.material-icons.chevron_right", None, White on Clear;
    /// All of a card with its lines. A theme gives it the space to the next one.
    Card: "{card}", "", None, Ink(0xf6f6f6) on Clear;
    CardBox: "{card} {box}", "", Some(Card), Ink(0xf6f6f6) on Clear;
    /// The picture of a card.
    CardImage: "{card} {box} div.cardScalable@0/3 {image} | {card} {box} div.cardScalable@0/3", "", Some(CardBox), Ink(0xf6f6f6) on Raise(0x252a31);
    /// The sign of a card without a picture.
    CardSign: "{card} {box} div.cardScalable@0/3 a.cardImageContainer.defaultCardBackground.defaultCardBackground1.cardContent.itemAction[role=img]@1/3", "span.cardImageIcon.material-icons.movie", Some(CardBox), Ink(0xf6f6f6) on Raise(0x252a31);
    /// The first line below a card.
    CardText: "{card} {box} div.cardText.cardTextCentered.cardText-first@1/3", "bdi", Some(CardBox), Ink(0xf6f6f6) on Clear;
    /// The other lines below a card.
    CardMore: "{card} {box} div.cardText.cardTextCentered.cardText-secondary@2/3", "bdi", Some(CardBox), Dim(0xa9a9a9) on Clear;
    /// A round button on a card with the pointer on it.
    CardButton: "{card} {box} div.cardScalable@0/3 div.cardOverlayContainer.itemAction@3/4 div.cardOverlayButton-br.flex@1/2 *button.cardOverlayButton.cardOverlayButton-hover.itemAction.paper-icon-button-light[is=paper-icon-button-light]@0/3", "span.material-icons.cardOverlayButtonIcon.cardOverlayButtonIcon-hover.more_vert", Some(CardImage), White on Fixed(0x101010df);
    /// The play button on a card with the pointer on it.
    CardPlay: "{card} {box} div.cardScalable@0/3 div.cardOverlayContainer.itemAction@3/4 *button.cardOverlayButton.cardOverlayButton-hover.itemAction.paper-icon-button-light.cardOverlayFab-primary[is=paper-icon-button-light]@0/2", "span.material-icons.cardOverlayButtonIcon.cardOverlayButtonIcon-hover.play_arrow", Some(CardImage), White on Fixed(0x101010dc);
    /// The groove of the progress on a card.
    Progress: "{card} {box} div.cardScalable@0/3 {image} div.innerCardFooter.fullInnerCardFooter.innerCardFooterClear div.itemProgressBar", "", Some(CardImage), White on Fixed(0x00000099);
    ProgressFill: "{card} {box} div.cardScalable@0/3 {image} div.innerCardFooter.fullInnerCardFooter.innerCardFooterClear div.itemProgressBar div.itemProgressBarForeground", "", Some(Progress), White on Accent(0x00a4dc);
    /// How many episodes are left.
    Count: "{card} {box} div.cardScalable@0/3 {image} div.cardIndicators div.countIndicator.indicator", "", Some(CardImage), White on Accent(0x00a4dc);
    /// The mark of a watched title.
    Watched: "{card} {box} div.cardScalable@0/3 {image} div.cardIndicators div.playedIndicator.indicator", "span.material-icons.indicatorIcon.check", Some(CardImage), White on Accent(0x00a4dc);
    LibraryCard: "{library}", "", None, Ink(0xf6f6f6) on Clear;
    LibraryBox: "{library} {box}", "", Some(LibraryCard), Ink(0xf6f6f6) on Clear;
    LibraryImage: "{library} {box} div.cardScalable@0/2 {image} | {library} {box} div.cardScalable@0/2", "", Some(LibraryBox), Ink(0xf6f6f6) on Raise(0x252a31);
    LibraryText: "{library} {box} div.cardText.cardTextCentered.cardText-first@1/2", "bdi", Some(LibraryBox), Ink(0xf6f6f6) on Clear;
    /// The ground behind the name and the buttons of a title.
    Ribbon: "{title} {ribbon}", "", None, Ink(0xf6f6f6) on Clear;
    /// The name of a title on its page.
    Name: "{title} {ribbon} div.infoWrapper@0/2 div.nameContainer@1/4 h1.itemName.infoText.parentNameLast", "bdi", Some(Ribbon), White on Clear;
    /// Year, length and so on.
    Facts: "{title} {ribbon} {facts} div.mediaInfoItem@0/5", "", Some(Ribbon), Ink(0xe0e5eb) on Clear;
    /// The age rating.
    Rating: "{title} {ribbon} {facts} div.mediaInfoItem.mediaInfoText.mediaInfoOfficialRating@2/5", "", Some(Ribbon), Ink(0xe0e5eb) on Clear;
    /// The main button of a page.
    Play: "{title} {ribbon} {buttons} *button.button-flat.btnPlay.detailButton.emby-button[is=emby-button][type=button][title=Play]@0/12", "div.detailButton-content span.material-icons.detailButton-icon.play_arrow", Some(Ribbon), White on Accent(0x007da5);
    /// The other buttons of a title.
    Button: "{title} {ribbon} {buttons} *button.button-flat.btnPlaystate.detailButton.emby-button[is=emby-playstatebutton][type=button][data-type=Movie]@8/12", "div.detailButton-content span.material-icons.detailButton-icon.check.playstatebutton-icon-unplayed", Some(Ribbon), Ink(0xf6f6f6) on Raise(0x292929);
    /// The heart of a favorite.
    Heart: "{title} {ribbon} {buttons} *button.button-flat.btnUserRating.detailButton.emby-button[is=emby-ratingbutton][type=button]@9/12", "div.detailButton-content span.material-icons.detailButton-icon.favorite", Some(Ribbon), Ink(0xf6f6f6) on Raise(0x292929);
    /// The button with all other actions of a title.
    More: "{title} {ribbon} {buttons} *button.button-flat.btnMoreCommands.detailButton.emby-button[is=emby-button][type=button]@11/12", "div.detailButton-content span.material-icons.detailButton-icon.more_vert", Some(Ribbon), Ink(0xf6f6f6) on Raise(0x292929);
    /// A list of tracks or versions on the page of a title.
    Tracks: "{title} {primary} form.trackSelections.focuscontainer-x@0/9 div.selectContainer.selectVideoContainer.trackSelectionFieldContainer.flex-shrink-zero@1/4 *select#embyselect1.selectVideo.detailTrackSelect.emby-select-withcolor.emby-select[is=emby-select]@1/3", "", Some(TracksBox), Ink(0xf6f6f6) on Raise(0x292929);
    /// The box around the lists of tracks and versions.
    TracksBox: "{title} {primary} form.trackSelections.focuscontainer-x@0/9", "", None, Ink(0xf6f6f6) on Clear;
    TracksName: "{title} {primary} form.trackSelections.focuscontainer-x@0/9 div.selectContainer.selectVideoContainer.trackSelectionFieldContainer.flex-shrink-zero@1/4 label.selectLabel@0/3", "", Some(TracksBox), Ink(0xf6f6f6) on Clear;
    Tagline: "{title} {primary} div.detailSectionContent@2/9 h3.tagline@1/11", "", None, Ink(0xf6f6f6) on Clear;
    Plot: "{title} {primary} div.detailSectionContent@2/9 p.overview.detail-clamp-text@2/11", "", None, Ink(0xf6f6f6) on Clear;
    /// The box around genres, studios and so on.
    Groups: "{title} {primary} div.itemDetailsGroup@3/9", "", None, Ink(0xf6f6f6) on Clear;
    /// The line with the genres.
    Group: "{title} {primary} {group}", "", Some(Groups), Ink(0xf6f6f6) on Clear;
    GroupName: "{title} {primary} {group} div.genresLabel.label@0/2", "", Some(Group), Dim(0xa9a9a9) on Clear;
    Link: "{title} {primary} {group} div.genres.content.focuscontainer-x@1/2 *a.button-link.emby-button[is=emby-linkbutton]@0/3", "", Some(Group), Ink(0xf6f6f6) on Clear;
    Person: "{title} {cast} *{card-tag}.overflowPortraitCard.personCard.card-withuserdata[data-type=Actor]@1/8", "", None, Ink(0xf6f6f6) on Clear;
    PersonBox: "{title} {cast} *{card-tag}.overflowPortraitCard.personCard.card-withuserdata[data-type=Actor]@1/8 {box}", "", Some(Person), Ink(0xf6f6f6) on Clear;
    PersonImage: "{title} {cast} *{card-tag}.overflowPortraitCard.personCard.card-withuserdata[data-type=Actor]@1/8 {box} div.cardScalable@0/3 {image} | {title} {cast} *{card-tag}.overflowPortraitCard.personCard.card-withuserdata[data-type=Actor]@1/8 {box} div.cardScalable@0/3", "", Some(PersonBox), Ink(0xf6f6f6) on Raise(0x252a31);
    PersonText: "{title} {cast} *{card-tag}.overflowPortraitCard.personCard.card-withuserdata[data-type=Actor]@1/8 {box} div.cardText.cardTextCentered.cardText-first@1/3", "bdi", Some(PersonBox), Ink(0xf6f6f6) on Clear;
    /// The line of an episode or a song in a list.
    Item: "{title} {primary} div#listChildrenCollapsible.verticalSection.detailVerticalSection.verticalSection-extrabottompadding@8/9 div#childrenContent@1/2 div.itemsContainer.padded-right.vertical-list[is=emby-itemscontainer] *div.listItem.listItem-border[data-type=Audio]@1/8", "div.listItemBody.itemAction.listItemBody-noleftpadding@1/4 div.listItemBodyText", None, Ink(0xf6f6f6) on Clear;
    ItemMore: "{title} {primary} div#listChildrenCollapsible.verticalSection.detailVerticalSection.verticalSection-extrabottompadding@8/9 div#childrenContent@1/2 div.itemsContainer.padded-right.vertical-list[is=emby-itemscontainer] *div.listItem.listItem-border[data-type=Audio]@1/8 div.secondary.listItemMediaInfo@2/4", "", Some(Item), Dim(0xa9a9a9) on Clear;
    /// The heading of a group of settings.
    FormHeading: "{form-page} h2.sectionTitle@0/20", "", None, Ink(0xf6f6f6) on Clear;
    /// The name of a setting.
    Setting: "{form-page} div.selectContainer.fldDisplayMode@4/20 label.selectLabel@0/4", "", None, Ink(0xf6f6f6) on Clear;
    /// What a setting does.
    SettingMore: "{form-page} div.selectContainer.fldDisplayMode@4/20 div.fieldDescription@2/4", "", None, Dim(0xa9a9a9) on Clear;
    /// A line of the page with the groups of the settings.
    SettingLine: "{body} div#reactRoot@0/4 div.mainAnimatedPages.skinBody@3/6 div#myPreferencesMenuPage.page.libraryPage.userPreferencesPage.noSecondaryNavPage.mainAnimatedPage[data-role=page] div.padded-left.padded-right.padded-bottom-page.padded-top div.readOnlyContent div.verticalSection.verticalSection-extrabottompadding@0/3 *a.emby-button.listItem-border.lnkDisplayPreferences[is=emby-linkbutton]@2/6 | {body} div#reactRoot@0/4 div.mainAnimatedPages.skinBody@3/6 div#myPreferencesMenuPage.page.libraryPage.userPreferencesPage.noSecondaryNavPage.mainAnimatedPage[data-role=page] div.padded-left.padded-right.padded-bottom-page.padded-top div.readOnlyContent div.verticalSection.verticalSection-extrabottompadding@0/3 *a.emby-button.listItem-border.lnkDisplayPreferences[is=emby-linkbutton]@2/6 div.listItem", "div.listItem div.listItemBody@1/2 div.listItemBodyText", None, Ink(0xf6f6f6) on Clear;
    /// A list to choose from.
    Choice: "{form-page} div.selectContainer.fldDisplayMode@4/20 *select#embyselect1.selectLayout.emby-select-withcolor.emby-select[is=emby-select]@1/4", "", None, Ink(0xf6f6f6) on Raise(0x292929);
    /// A switch or a box that is off.
    Check: "{form-page} {check} *input#chkFadein.emby-checkbox[type=checkbox][is=emby-checkbox]@0/3+span.checkboxLabel@1/3+span.checkboxOutline@2/3", "span.material-icons.checkboxIcon.checkboxIcon-checked.check", None, White on Clear;
    CheckOn: "{form-page} {check} *input#chkFadein.emby-checkbox:checked[type=checkbox][is=emby-checkbox]@0/3+span.checkboxLabel@1/3+span.checkboxOutline@2/3", "span.material-icons.checkboxIcon.checkboxIcon-checked.check", None, White on Accent(0x007da5);
    /// The words next to a switch or a box.
    CheckText: "{form-page} {check} input#chkFadein.emby-checkbox[type=checkbox][is=emby-checkbox]@0/3+span.checkboxLabel@1/3", "", None, Ink(0xf6f6f6) on Clear;
    /// A field to type in.
    Field: "{form-page} div.inputContainer.inputContainer-withDescription@9/20 *input#txtLibraryPageSize.emby-input[is=emby-input][type=number]@1/3", "", None, Ink(0xf6f6f6) on Raise(0x292929);
    FieldName: "{form-page} div.inputContainer.inputContainer-withDescription@9/20 label.inputLabel.inputLabelUnfocused@0/3", "", None, Dim(0xcacaca) on Clear;
    /// The button that saves a page or a dialog.
    Submit: "{form-page} *button.raised.button-submit.block.btnSave.emby-button[is=emby-button][type=submit]@19/20", "span", None, White on Accent(0x007da5);
    /// A search field.
    Search: "{search} div.padded-left.padded-right.searchFields@0/2 div.searchFieldsInner.flex.align-items-center.justify-content-center div.inputContainer.flex-grow@1/2 *input#searchTextInput.emby-input.searchfields-txtSearch[type=text]@1/2", "", None, Ink(0xf6f6f6) on Raise(0x292929);
    /// One of the letters next to a library.
    Letter: "{library-page} {letters} *button.alphaPickerButton.alphaPickerButton-vertical@3/27", "", None, Ink(0xf6f6f6) on Clear;
    LetterOn: "{library-page} {letters} *button.alphaPickerButton.alphaPickerButton-vertical.alphaPickerButton-selected@3/27", "", None, White on Accent(0x007da5);
    /// What darkens the page behind a dialog.
    Shade: "{body} div.dialogBackdrop.dialogBackdropOpened@4/6", "", None, Ink(0xf6f6f6) on Fixed(0x00000099);
    Menu: "{menu}", "", None, Ink(0xf6f6f6) on Panel(0x202124);
    MenuHeading: "{menu} div.actionSheetContent h1.actionSheetTitle@0/2", "", Some(Menu), Ink(0xf6f6f6) on Clear;
    MenuLine: "{menu} div.actionSheetContent div.actionSheetScroller.scrollY *button.listItem.listItem-button.actionSheetMenuItem.emby-button[is=emby-button][type=button][data-id=edit]@2/12", "div.listItemBody.actionsheetListItemBody@1/2 div.listItemBodyText.actionSheetItemText", Some(Menu), Ink(0xf6f6f6) on Clear;
    /// The sign of a line of a menu.
    MenuSign: "{menu} div.actionSheetContent div.actionSheetScroller.scrollY *button.listItem.listItem-button.actionSheetMenuItem.emby-button[is=emby-button][type=button][data-id=edit]@2/12 span.actionsheetMenuItemIcon.listItemIcon.listItemIcon-transparent.material-icons.edit@0/2", "", Some(Menu), Ink(0xf6f6f6) on Clear;
    Dialog: "{dialog}", "", None, Ink(0xf6f6f6) on Panel(0x202124);
    DialogHead: "{dialog} div.formDialogHeader@0/2", "", Some(Dialog), Ink(0xf6f6f6) on Clear;
    DialogHeading: "{dialog} div.formDialogHeader@0/2 h3.formDialogHeaderTitle@1/3", "", Some(DialogHead), Ink(0xf6f6f6) on Clear;
    DialogField: "{dialog} {dialog-form} div.inputContainer@1/26 *input#txtName.emby-input[is=emby-input][type=text]@1/2", "", Some(Dialog), Ink(0xf6f6f6) on Raise(0x292929);
    DialogSubmit: "{dialog} {dialog-form} div.formDialogFooter@9/10 *button.raised.button-submit.block.btnSave.formDialogFooterItem.emby-button[is=emby-button][type=submit]@2/3", "span", Some(Dialog), White on Accent(0x007da5);
    /// A button that is not the main one, on a page or in a dialog.
    Raised: "{dialog} {dialog-form} div.formDialogFooter@9/10 *button.raised.button-cancel.block.btnCancel.formDialogFooterItem.emby-button[is=emby-button][type=button]@0/3", "span", Some(Dialog), Ink(0xf6f6f6) on Raise(0x292929);
    /// A message at the edge of the window.
    Message: "{body} div.toastContainer@4/6 div.toast.toastVisible", "", None, Ink(0xf6f6f6) on Panel(0x202124);
    /// The side menu.
    Drawer: "{body} div#reactRoot@0/4 div@2/6 div.mainDrawer.transition.touch-menu-la.drawer-open@0/3", "", None, Ink(0xf6f6f6) on Panel(0x101010);
    DrawerLine: "{body} div#reactRoot@0/4 div@2/6 div.mainDrawer.transition.touch-menu-la.drawer-open@0/3 {drawer} *a.lnkMediaFolder.navMenuOption.emby-button[is=emby-linkbutton]@1/8", "span.sectionName.navMenuOptionText@1/2", Some(Drawer), Ink(0xf6f6f6) on Clear;
    DrawerLineOn: "{body} div#reactRoot@0/4 div@2/6 div.mainDrawer.transition.touch-menu-la.drawer-open@0/3 {drawer} *a.lnkMediaFolder.navMenuOption.emby-button.navMenuOption-selected[is=emby-linkbutton]@1/8", "span.sectionName.navMenuOptionText@1/2", Some(Drawer), White on Accent(0x007da5);
    /// The bar of what plays, below every page.
    Bar: "{bar}", "", None, Ink(0xf6f6f6) on Panel(0x101319);
    BarText: "{bar} {bar-text}", "div@0/2", Some(Bar), Ink(0xf6f6f6) on Clear;
    BarMore: "{bar} {bar-text} div.nowPlayingBarSecondaryText@1/2", "", Some(Bar), Dim(0xa9a9a9) on Clear;
    BarButton: "{bar} div.nowPlayingBarTop div.nowPlayingBarCenter[dir=ltr]@2/4 *button.playPauseButton.mediaButton.paper-icon-button-light[is=paper-icon-button-light]@1/5", "span.material-icons.pause", Some(Bar), Ink(0xf6f6f6) on Clear;
    /// The groove of a slider.
    Slider: "{bar} div.nowPlayingBarTop {slider}", "", Some(Bar), Ink(0xf6f6f6) on Fixed(0xffffff55);
    SliderFill: "{bar} div.nowPlayingBarTop {slider} div.mdl-slider-background-flex-inner div.mdl-slider-background-lower@0/2", "", Some(Slider), Ink(0xf6f6f6) on Accent(0x00a4dc);
    /// The ground of the controls over a video.
    VideoBar: "{video}", "", None, White on Fixed(0x090b10dd);
    /// The buttons over a video.
    VideoButton: "{video} div.osdControls@1/2 div.buttons.focuscontainer-x@3/4 *button.btnPause.autoSize.paper-icon-button-light[is=paper-icon-button-light]@3/18", "span.xlargePaperIconButton.material-icons.pause", None, White on Clear;
    VideoFill: "{video} div.osdControls@1/2 div.sliderContainer.flex@2/4 {video-slider} div.mdl-slider-background-flex-inner div.mdl-slider-background-lower@0/2", "", None, White on Accent(0x00a4dc);
    /// A program in the guide.
    Program: "{guide} div.guideVerticalScroller.flex.flex-grow.programContainer.guideScroller.emby-scroller.scrollY[is=emby-scroller]@1/3 div.scrollSlider.flex.flex-grow.flex-direction-row div.programGrid@1/2 div.channelPrograms@1/8 *button.programCell.itemAction[type=button]@1/20", "div.guideProgramName div.guide-programNameCaret", None, Ink(0xf6f6f6) on Fixed(0x80808018);
    /// A channel in the guide.
    Channel: "{guide} div.guideVerticalScroller.flex.flex-grow.programContainer.guideScroller.emby-scroller.scrollY[is=emby-scroller]@1/3 div.scrollSlider.flex.flex-grow.flex-direction-row div.channelsContainer@0/2 *button.guide-channelHeaderCell.itemAction[type=button][data-type=TvChannel]@1/8", "div.guideChannelName", None, Ink(0xf6f6f6) on Clear;
    /// The page to sign in.
    SignIn: "{sign-in} | {sign-in-frame}", "", None, Ink(0xf6f6f6) on Clear;
    SignInField: "{sign-in} div.inputContainer@1/6 *input#txtManualName.emby-input[is=emby-input][type=text]@1/2", "", Some(SignIn), Ink(0xf6f6f6) on Raise(0x292929);
    SignInButton: "{sign-in} *button.raised.button-submit.block.emby-button[is=emby-button][type=submit]@4/6", "span", Some(SignIn), White on Accent(0x008cbf);
}

impl Row {
    /// The path of the part itself, and then of the other elements that can carry its ground.
    pub fn paths(&self) -> impl Iterator<Item = &'static str> {
        self.path.split('|').map(str::trim)
    }
}

impl Part {
    /// Whether its path is another one on another page.
    pub fn has_places(self) -> bool {
        let path = self.row().path;
        path.starts_with("{place}") || path.starts_with("{card}")
    }

    /// Whether its ground is the accent of the app, also the one that a user chooses.
    pub fn has_accent(self) -> bool {
        // Before there were themes for all parts, the tab that is on had the color of the user too.
        matches!(self.row().ground, Fill::Accent(_)) || self == Self::TabOn
    }

    /// Whether the web page draws no ground of its own there. If a theme only colors its words, the ground of the app would
    /// not go with them.
    pub fn is_flat(self) -> bool {
        matches!(self, Self::Tab | Self::TabOn)
    }
}

/// The pieces that many paths have in common.
fn piece(name: &str, form: Form, place: Place) -> &'static str {
    match (name, form, place) {
        ("place", _, Place::Home) => {
            "body.withSectionTabs.libraryDocument[dir=ltr]@1/2 div#reactRoot@0/4 div.mainAnimatedPages.skinBody@3/6 div#indexPage.page.homePage.libraryPage.allLibraryPage.pageWithAbsoluteTabs.withTabs.mainAnimatedPage[data-role=page] div#homeTab.tabContent.pageTabContent.is-active@0/2 div.sections.homeSectionsContainer"
        }
        ("place", _, Place::Library) | ("library-page", ..) => {
            "body.withSectionTabs.libraryDocument[dir=ltr]@1/2 div#reactRoot@0/4 div.mainAnimatedPages.skinBody@3/6 div#moviesPage.page.libraryPage.collectionEditorPage.pageWithAbsoluteTabs.withTabs.mainAnimatedPage[data-role=page] div#moviesTab.pageTabContent.is-active@0/5"
        }
        ("place", _, Place::Title) | ("title", ..) => {
            "{body} div#reactRoot@0/4 div.mainAnimatedPages.skinBody@3/6 div#itemDetailPage.page.libraryPage.itemDetailPage.noSecondaryNavPage.selfBackdropPage.mainAnimatedPage[data-role=page] div.detailPageWrapperContainer@2/3"
        }
        ("place", _, Place::Search) | ("search", ..) => {
            "{body} div#reactRoot@0/4 div.skinBody@4/6 div#searchPage.page.mainAnimatedPage.libraryPage.allLibraryPage.noSecondaryNavPage[data-role=page]"
        }
        ("place", _, Place::SignIn) => {
            "{body} div#reactRoot@0/4 div.mainAnimatedPages.skinBody@3/6 div#loginPage.page.standalonePage.mainAnimatedPage[data-role=page]"
        }
        ("sign-in-frame", ..) => {
            "{body} div#reactRoot@0/4 div.mainAnimatedPages.skinBody@3/6 div#loginPage.page.standalonePage.mainAnimatedPage[data-role=page] div.padded-left.padded-right.padded-bottom-page.margin-auto-y"
        }

        ("body", ..) => "body.libraryDocument[dir=ltr]@1/2",
        ("header", ..) => {
            "body.withSectionTabs.libraryDocument[dir=ltr]@1/2 div#reactRoot@0/4 div@2/6 div.skinHeader.focuscontainer-x.skinHeader-withBackground.skinHeader-blurred.noHomeButtonHeader@1/3"
        }
        ("tabs", ..) => {
            "{header} div.headerTabs.sectionTabs@1/2 div.tabs-viewmenubar.emby-tabs.focusable.scrollX.hiddenScrollX.smoothScrollX[is=emby-tabs] div.emby-tabs-slider"
        }
        ("shelf", _, Place::Home) => "div.verticalSection.section1.emby-scroller-container@1/10",
        ("shelf", _, Place::Library) => "div.verticalSection.emby-scroller-container@1/4",
        ("shelf", _, Place::Title) => {
            "div.detailPageSecondaryContainer.padded-bottom-page@1/2 div.detailPageContent div#similarCollapsible.verticalSection.detailVerticalSection.verticalSection-extrabottompadding.emby-scroller-container@11/12"
        }
        ("shelf", _, Place::Search) => {
            "div.searchResults.padded-top.padded-bottom-page@1/2 div.verticalSection.emby-scroller-container@0/9"
        }
        ("card", _, Place::Home) => {
            "{place} {shelf} {cards} *{card-tag}.overflowBackdropCard.card-withuserdata[data-type=Movie]@1/8"
        }
        ("card", _, Place::Library) => {
            "{place} div.itemsContainer.padded-left.padded-right.padded-right-withalphapicker.vertical-wrap[is=emby-itemscontainer]@2/4 *{card-tag}.portraitCard.card-withuserdata[data-type=Movie]@1/100"
        }
        ("card", ..) => {
            "{place} {shelf} {cards} *{card-tag}.overflowPortraitCard.card-withuserdata[data-type=Movie]@1/16"
        }
        ("card-tag", Form::Desktop, _) => "div.card.card-hoverable",
        ("card-tag", Form::Tv, _) => "button.card.show-focus.show-animation.itemAction",
        ("card-tag", Form::Phone, _) => "div.card",
        ("cards", ..) => {
            "div.padded-top-focusscale.padded-bottom-focusscale.emby-scroller[is=emby-scroller]@2/3 div.itemsContainer.scrollSlider.focuscontainer-x.animatedScrollX[is=emby-itemscontainer]"
        }
        ("box", ..) => "div.cardBox.cardBox-bottompadded",
        ("image", Form::Tv, _) => {
            "div.cardImageContainer.coveredImage.cardContent.lazy.blurhashed.lazy-image-fadein-fast[style=background-image:url(a)]@2/3"
        }
        ("image", ..) => {
            "a.cardImageContainer.coveredImage.cardContent.itemAction.lazy.blurhashed.lazy-image-fadein-fast[role=img][style=background-image:url(a)]@2/4"
        }
        ("library", ..) => {
            "body.withSectionTabs.libraryDocument[dir=ltr]@1/2 div#reactRoot@0/4 div.mainAnimatedPages.skinBody@3/6 div#indexPage.page.homePage.libraryPage.allLibraryPage.pageWithAbsoluteTabs.withTabs.mainAnimatedPage[data-role=page] div#homeTab.tabContent.pageTabContent.is-active@0/2 div.sections.homeSectionsContainer div.verticalSection.section0.emby-scroller-container@0/10 {cards} *{card-tag}.overflowBackdropCard.card-withuserdata[data-type=CollectionFolder]@1/8"
        }
        ("ribbon", ..) => "div.detailPagePrimaryContainer@0/2 div.detailRibbon.padded-left.padded-right@1/3",
        ("facts", ..) => "div.infoWrapper@0/2 div.itemMiscInfo.itemMiscInfo-primary@2/4",
        ("buttons", ..) => "div.mainDetailButtons.focuscontainer-x@1/2",
        ("primary", ..) => {
            "div.detailPagePrimaryContainer@0/2 div.detailPagePrimaryContent.padded-right@2/3 div.detailSection"
        }
        ("group", ..) => "div.itemDetailsGroup@3/9 div.detailsGroupItem.genresGroup@0/4",
        ("cast", ..) => {
            "div.detailPageSecondaryContainer.padded-bottom-page@1/2 div.detailPageContent div#castCollapsible.verticalSection.detailVerticalSection.emby-scroller-container@5/12 div.padded-top-focusscale.padded-bottom-focusscale.no-padding.emby-scroller[is=emby-scroller]@2/3 div#castContent.scrollSlider.focuscontainer-x.itemsContainer.animatedScrollX[is=emby-itemscontainer]"
        }
        ("form-page", ..) => {
            "{body} div#reactRoot@0/4 div.mainAnimatedPages.skinBody@3/6 div#displayPreferencesPage.page.libraryPage.userPreferencesPage.noSecondaryNavPage.mainAnimatedPage[data-role=page] div.settingsContainer.padded-left.padded-right.padded-bottom-page form"
        }
        ("check", ..) => "div.checkboxContainer.checkboxContainer-withDescription@8/20 label.emby-checkbox-label@0/2",
        ("letters", ..) => {
            "div.alphaPicker.alphaPicker-fixed.alphaPicker-vertical.focusable.alphabetPicker-right.alphaPicker-fixed-right@1/4 div.alphaPickerRow.alphaPickerRow-vertical"
        }
        ("menu", Form::Tv, _) => {
            "{body} div.dialogContainer@5/6 div.focuscontainer.dialog.dialog-fixedSize.dialog-fullscreen.actionsheet-fullscreen.actionSheet.opened"
        }
        ("menu", ..) => {
            "{body} div.dialogContainer@5/6 div.focuscontainer.dialog.actionsheet-not-fullscreen.actionSheet.centeredDialog.opened"
        }
        ("dialog", ..) => {
            "{body} div.dialogContainer@5/6 div.focuscontainer.dialog.dialog-fixedSize.dialog-small.formDialog.opened"
        }
        ("dialog-form", ..) => {
            "div.formDialogContent.smoothScrollY@1/2 form.editItemMetadataForm.editMetadataForm.dialogContentInner.dialog-content-centered div.metadataFormFields"
        }
        ("drawer", ..) => {
            "div.mainDrawer-scrollContainer.scrollContainer.focuscontainer-y.scrollY div.libraryMenuOptions@3/6"
        }
        ("bar", ..) => "{body} div.appfooter@2/5 div.nowPlayingBar",
        ("bar-text", ..) => "div.nowPlayingBarTop div.nowPlayingBarInfoContainer@1/4 div.nowPlayingBarText@1/2",
        ("slider", ..) => {
            "div.nowPlayingBarPositionContainer.sliderContainer.mdl-slider-container[dir=ltr]@0/4 div.mdl-slider-background-flex-container@1/3 div.mdl-slider-background-flex"
        }
        ("video", ..) => {
            "body.osd-hidden[dir=ltr]@1/2 div#reactRoot@0/4 div.mainAnimatedPages.skinBody@3/6 div#videoOsdPage.page.selfBackdropPage.mainAnimatedPage[data-role=page] div.videoOsdBottom.videoOsdBottom-maincontrols@1/2"
        }
        ("video-slider", ..) => {
            "div.osdPositionSliderContainer.mdl-slider-container.flex-grow@1/3 div.mdl-slider-background-flex-container@1/3 div.mdl-slider-background-flex"
        }
        ("guide", ..) => {
            "body.withSectionTabs.libraryDocument[dir=ltr]@1/2 div#reactRoot@0/4 div.mainAnimatedPages.skinBody@3/6 div#liveTvSuggestedPage.page.libraryPage.liveTvPage.pageWithAbsoluteTabs.withTabs.mainAnimatedPage[data-role=page] div.liveTvContainer div#guideTab.pageTabContent.flexPageTabContent.absolutePageTabContent.is-active.tvguide@1/6"
        }
        ("sign-in", ..) => "{sign-in-frame} form.manualLoginForm.margin-auto-x@1/3",
        _ => unreachable!("{name}"),
    }
}

/// One element of a path.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Node<'a> {
    pub tag: &'a str,
    pub id: &'a str,
    pub classes: &'a str,
    pub attributes: &'a str,
    /// Its place among its siblings and their number.
    pub at: (usize, usize),
    pub is_checked: bool,
    /// The pointer or the remote is on it.
    pub is_touched: bool,
    /// The next node stands next to it and not in it.
    pub has_next: bool,
}

/// Writes out the pieces of a path.
pub fn expand(path: &str, form: Form, place: Place) -> String {
    let mut path = path.to_owned();
    while let Some((start, end)) = path.find('{').zip(path.find('}')) {
        path = [
            &path[..start],
            piece(&path[start + 1..end], form, place),
            &path[end + 1..],
        ]
        .concat();
    }
    if form == Form::Tv {
        path.split(' ').map(shows_focus).collect::<Vec<_>>().join(" ")
    } else {
        path
    }
}

/// On a TV the buttons of the web page have a class more, by which a theme says how a selected one looks.
fn shows_focus(node: &str) -> String {
    let is_button =
        node.starts_with('*') && (node.contains(".emby-button") || node.contains(".paper-icon-button-light"));
    if !is_button || node.contains(".show-focus") {
        return node.to_owned();
    }
    let end = node.find(['[', ':', '@']).unwrap_or(node.len());
    [&node[..end], ".show-focus", &node[end..]].concat()
}

/// The nodes of a path that [`expand`] wrote out. A node is `tag#id.class.class:checked[name=value]@1/8`, the second of
/// eight children. A `*` is before the one that the pointer is on, a `+` between siblings.
pub fn nodes(path: &str) -> impl Iterator<Item = Node<'_>> {
    path.split_ascii_whitespace().flat_map(|step| {
        let mut rest = step.split('+').peekable();
        std::iter::from_fn(move || {
            let text = rest.next()?;
            let (text, is_touched) = text.strip_prefix('*').map_or((text, false), |text| (text, true));
            let (text, at) = text.split_once('@').unwrap_or((text, "0/1"));
            let (index, count) = at.split_once('/').unwrap_or((at, "1"));
            let (text, attributes) = text.split_at(text.find('[').unwrap_or(text.len()));
            let (text, is_checked) = text.strip_suffix(":checked").map_or((text, false), |text| (text, true));
            let (text, classes) = text.split_once('.').unwrap_or((text, ""));
            let (tag, id) = text.split_once('#').unwrap_or((text, ""));
            Some(Node {
                tag,
                id,
                classes,
                attributes,
                at: (index.parse().unwrap_or(0), count.parse().unwrap_or(1)),
                is_checked,
                is_touched,
                has_next: rest.peek().is_some(),
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_has_the_page_and_the_card() {
        let path = expand(Part::CardText.row().path, Form::Tv, Place::Title);
        let nodes: Vec<_> = nodes(&path).collect();
        assert!(
            nodes
                .iter()
                .any(|node| node.id == "itemDetailPage" && node.attributes == "[data-role=page]")
        );
        let card = nodes.iter().find(|node| node.is_touched).unwrap();
        assert_eq!((card.tag, card.at), ("button", (1, 16)));
        assert!(card.classes.starts_with("card.show-focus"));
        assert_eq!(
            nodes.last().unwrap().classes,
            "cardText.cardTextCentered.cardText-first"
        );
    }

    #[test]
    fn siblings_stay_next_to_each_other() {
        let path = expand(Part::CheckOn.row().path, Form::Desktop, Place::Home);
        let all: Vec<_> = nodes(&path).collect();
        let last = &all[all.len() - 3..];
        let seen: Vec<_> = last
            .iter()
            .map(|node| (node.classes, node.is_checked, node.has_next))
            .collect();
        assert_eq!(
            seen,
            [
                ("emby-checkbox", true, true),
                ("checkboxLabel", false, true),
                ("checkboxOutline", false, false)
            ]
        );
    }

    #[test]
    fn every_path_starts_at_the_body() {
        for &part in Part::ALL {
            for form in [Form::Desktop, Form::Tv, Form::Phone] {
                for place in Place::ALL {
                    let row = part.row();
                    let path = expand(row.path.split('|').next().unwrap(), form, place);
                    let path = format!("{path} {}", row.leaf);
                    assert!(
                        path.starts_with("body.") && !path.contains(['{', '}']),
                        "{part:?}: {path}"
                    );
                    for node in nodes(&path) {
                        assert!(!node.tag.is_empty() && node.at.0 < node.at.1, "{part:?}: {node:?}");
                    }
                    // The pointer that is on a button of a card is on the card, too.
                    assert!(nodes(&path).filter(|node| node.is_touched).count() <= 2, "{part:?}");
                }
            }
        }
    }
}
