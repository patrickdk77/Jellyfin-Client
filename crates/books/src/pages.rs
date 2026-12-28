use hayro::{
    PixmapSettings, RenderCache, RenderSettings,
    hayro_interpret::InterpreterSettings,
    hayro_syntax::{LoadPdfError, Pdf},
    render,
    vello_cpu::color::palette::css::WHITE,
};
use image::{ImageReader, imageops::FilterType};
use jfc_text::t;
use std::{
    cmp::Ordering,
    fs::File,
    io::{self, Read},
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
};
use tempfile::TempDir;

const LARGEST_BOOK: u64 = 4 << 30;
const COMIC_INFO: &str = "ComicInfo.xml";

pub struct Pages {
    source: Source,
    pub right_to_left: bool,
}

enum Source {
    Comic { files: Vec<PathBuf>, _dir: TempDir },
    Pdf(Box<Pdf>),
}

pub struct Page {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Pages {
    pub(crate) fn pdf(path: &Path) -> Result<Self, String> {
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        let pdf = catch_unwind(|| Pdf::new(data))
            .map_err(|_| t!("This PDF is damaged"))?
            .map_err(|e| match e {
                LoadPdfError::Decryption(_) => t!("This PDF needs a password"),
                LoadPdfError::Invalid => t!("This PDF is damaged"),
            })?;
        if pdf.pages().is_empty() {
            return Err(t!("This book has no pages").into());
        }
        Ok(Self {
            source: Source::Pdf(Box::new(pdf)),
            right_to_left: false,
        })
    }

    pub(crate) fn comic(path: &Path, start: &[u8]) -> Result<Self, String> {
        let dir = tempfile::tempdir_in(path.parent().unwrap_or(path)).map_err(|e| e.to_string())?;
        let mut pages: Vec<(String, PathBuf)> = Vec::new();
        let mut left = LARGEST_BOOK;
        let mut right_to_left = false;
        let mut add = |name: String, data: &mut dyn Read| -> io::Result<()> {
            if is_page(&name) {
                let file = dir.path().join(pages.len().to_string());
                left -= io::copy(&mut data.take(left), &mut File::create(&file)?)?;
                if left == 0 {
                    return Err(io::Error::other(t!("it is too large")));
                }
                pages.push((name, file));
            } else if name.ends_with(COMIC_INFO) {
                let mut info = String::new();
                data.take(1 << 20).read_to_string(&mut info)?;
                right_to_left = info.contains("YesAndRightToLeft");
            }
            Ok(())
        };
        if start.starts_with(b"PK") {
            unzip(path, &mut add)
        } else if start.starts_with(b"Rar!") {
            unrar(path, &mut add)
        } else if start.starts_with(b"7z\xbc\xaf\x27\x1c") {
            sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())
                .and_then(|mut archive| {
                    archive.for_each_entries(|entry, data| {
                        add(entry.name.clone(), data)?;
                        Ok(true)
                    })
                })
                .map_err(|e| e.to_string())
        } else {
            untar(path, &mut add).map_err(|e| e.to_string())
        }
        .map_err(|e| t!("Could not open this book: %{error}", error = e))?;
        if pages.is_empty() {
            return Err(t!("This book has no pages").into());
        }
        pages.sort_by(|(a, _), (b, _)| by_name(a, b));
        Ok(Self {
            source: Source::Comic {
                files: pages.into_iter().map(|(_, file)| file).collect(),
                _dir: dir,
            },
            right_to_left,
        })
    }

    pub fn count(&self) -> usize {
        match &self.source {
            Source::Comic { files, .. } => files.len(),
            Source::Pdf(pdf) => pdf.pages().len(),
        }
    }

    /// Whether the book has upright pages. Two of them fit next to each other on a wide screen. The first ones say it.
    pub fn are_upright(&self) -> bool {
        let count = self.count().min(20);
        let is_upright = |index: &usize| {
            let sides = catch_unwind(AssertUnwindSafe(|| match &self.source {
                Source::Comic { files, .. } => {
                    let image = ImageReader::open(&files[*index]).ok()?;
                    let (width, height) = image.with_guessed_format().ok()?.into_dimensions().ok()?;
                    Some((width as f32, height as f32))
                }
                Source::Pdf(pdf) => Some(pdf.pages().get(*index)?.render_dimensions()),
            }));
            sides.ok().flatten().is_some_and(|(width, height)| width < height)
        };
        (0..count).filter(is_upright).count() * 2 > count
    }

    pub fn page(&self, index: usize, max_width: u32, max_height: u32) -> Option<Page> {
        catch_unwind(AssertUnwindSafe(|| match &self.source {
            Source::Comic { files, .. } => {
                let image = ImageReader::open(files.get(index)?)
                    .ok()?
                    .with_guessed_format()
                    .ok()?
                    .decode()
                    .ok()?;
                let image = if image.width() > max_width || image.height() > max_height {
                    image.resize(max_width, max_height, FilterType::CatmullRom)
                } else {
                    image
                };
                let image = image.into_rgba8();
                Some((image.width(), image.height(), image.into_raw()))
            }
            Source::Pdf(pdf) => {
                let page = pdf.pages().get(index)?;
                let (width, height) = page.render_dimensions();
                let scale = (max_width as f32 / width).min(max_height as f32 / height);
                let pixmap = render(
                    page,
                    &RenderCache::new(),
                    &InterpreterSettings::default(),
                    &RenderSettings::default(),
                    &PixmapSettings {
                        x_scale: scale,
                        y_scale: scale,
                        bg_color: WHITE,
                    },
                );
                Some((
                    pixmap.width().into(),
                    pixmap.height().into(),
                    pixmap.data_as_u8_slice().to_vec(),
                ))
            }
        }))
        .ok()?
        .map(|(width, height, mut bgra)| {
            for pixel in bgra.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            Page { width, height, bgra }
        })
    }
}

type Add<'a> = &'a mut dyn FnMut(String, &mut dyn Read) -> io::Result<()>;

fn unzip(path: &Path, add: Add) -> Result<(), String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
        let name = entry.name().map_err(|e| e.to_string())?.into_owned();
        add(name, &mut entry).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn unrar(path: &Path, add: Add) -> Result<(), String> {
    let archive = rars::ArchiveReader::read_path(path).map_err(|e| e.to_string())?;
    let names: Vec<_> = archive.members().map(|member| member.meta.name_lossy()).collect();
    let wanted: Vec<_> = (0..names.len())
        .filter(|&index| is_page(&names[index]) || names[index].ends_with(COMIC_INFO))
        .collect();
    let members = archive
        .read_members_iter(&wanted, rars::ArchiveReadOptions::new())
        .map_err(|e| e.to_string())?;
    for member in members {
        let (index, data) = member.map_err(|e| e.to_string())?;
        add(names[index].clone(), &mut data.as_slice()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn untar(path: &Path, add: Add) -> io::Result<()> {
    for entry in tar::Archive::new(File::open(path)?).entries()? {
        let mut entry = entry?;
        if entry.header().entry_type().is_file() {
            add(entry.path()?.to_string_lossy().into_owned(), &mut entry)?;
        }
    }
    Ok(())
}

fn is_page(name: &str) -> bool {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    !file.starts_with('.')
        && file.rsplit_once('.').is_some_and(|(_, extension)| {
            ["jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "avif", "jxl"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

pub(crate) fn by_name(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a, b);
    loop {
        let digits = |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (l, r) = (digits(left), digits(right));
        let order = if l > 0 && r > 0 {
            let (x, y) = (left[..l].trim_start_matches('0'), right[..r].trim_start_matches('0'));
            (left, right) = (&left[l..], &right[r..]);
            x.len().cmp(&y.len()).then_with(|| x.cmp(y))
        } else {
            let (mut l, mut r) = (left.chars(), right.chars());
            let order = match (l.next(), r.next()) {
                (Some(x), Some(y)) => x.to_lowercase().cmp(y.to_lowercase()),
                (x, y) => return x.cmp(&y).then_with(|| a.cmp(b)),
            };
            (left, right) = (l.as_str(), r.as_str());
            order
        };
        if order.is_ne() {
            return order;
        }
    }
}
