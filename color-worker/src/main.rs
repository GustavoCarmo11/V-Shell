mod extract;
mod terminal;

use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, ImageFormat, RgbImage};

use material_color_utils::{hct::Hct, utils::color_utils::Argb};

use std::{env, error::Error, fs, io, path::PathBuf, process};

use material_color_utils::{
    dynamic::{color_spec::SpecVersion, variant::Variant},
    theme_from_color, MaterializedScheme,
};

fn main() {
    if let Err(error) = run() {
        eprintln!("color-worker: {error}");
        process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);

    // Primeiro argumento: wallpaper original.
    let input = args.next().map(PathBuf::from).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Informe o caminho do wallpaper",
        )
    })?;

    // Segundo argumento: arquivo de paleta.
    let output = args.next().map(PathBuf::from).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "Informe o caminho da paleta")
    })?;

    // Terceiro argumento: imagem otimizada (opcional).
    let display_output = args.next().map(PathBuf::from);

    // Não permite argumentos extras.
    if args.next().is_some() {
        return Err("Uso: color-worker <imagem> <paleta> [imagem-otimizada]".into());
    }

    if !input.is_file() {
        return Err(format!("Imagem não encontrada: {}", input.display()).into());
    }

    println!("Analisando wallpaper: {}", input.display());

    // Decodifica a imagem.
    let original = image::open(&input)?;
    // --------------------------------------------------
    // OPTIMIZED DISPLAY IMAGE
    // --------------------------------------------------

    if let Some(display_path) = display_output {
        // Redimensiona sem ampliar imagens pequenas,
        // preservando a proporção original.
        let display_image = original.thumbnail(1920, 1200);

        if let Some(parent) = display_path.parent() {
            fs::create_dir_all(parent)?;
        }

        // Grava em arquivo temporário para evitar
        // deixar um arquivo incompleto no cache.
        let temporary = display_path.with_extension("tmp.png");

        display_image.save(&temporary)?;
        fs::rename(&temporary, &display_path)?;

        println!(
            "Display image: {}x{}",
            display_image.width(),
            display_image.height()
        );

        println!("Optimized wallpaper saved: {}", display_path.display());
    }
    // Caelestia scores a nearest-neighbor JPEG thumbnail. Keep it in memory.
    let thumbnail = if original.width() > 128 || original.height() > 128 {
        original.resize(128, 128, FilterType::Nearest)
    } else {
        original
    };
    let mut sample = Vec::new();
    JpegEncoder::new_with_quality(&mut sample, 75).encode_image(&thumbnail.to_rgb8())?;
    let thumbnail = image::load_from_memory_with_format(&sample, ImageFormat::Jpeg)?;
    let pixels = thumbnail.to_rgb8();
    // --------------------------------------------------
    // WALLPAPER LIGHT / DARK DETECTION
    // --------------------------------------------------

    // Reduz a thumbnail para 1x1 utilizando Lanczos.
    let average_image = thumbnail.resize_exact(1, 1, FilterType::Lanczos3);

    let [r, g, b] = average_image.to_rgb8().get_pixel(0, 0).0;
    let average_argb = Argb::from_rgb(r, g, b);

    // Calcula o Tone perceptual HCT.
    let average_hct = Hct::from_argb(average_argb);
    let suggested_mode = if average_hct.tone() > 60.0 {
        "light"
    } else {
        "dark"
    };

    println!("Wallpaper brightness: HCT Tone {:.1}", average_hct.tone());

    println!("Suggested mode: {suggested_mode}");

    println!("Thumbnail: {}x{}", thumbnail.width(), thumbnail.height());

    let colorfulness = calc_colourfulness(&pixels);
    let source = extract::source_color(&pixels, average_argb);
    let (variant, variant_name) = if source.dominant || colorfulness >= 20.0 {
        (Variant::TonalSpot, "tonalspot")
    } else if colorfulness < 10.0 && source.color.chroma() < 15.0 {
        (Variant::Neutral, "neutral")
    } else {
        // Preserve small colored details on generally muted wallpapers.
        (Variant::Content, "content")
    };
    let source_seed = source.color.to_argb();

    println!("Colorfulness: {colorfulness:.2}");
    println!("Selected variant: {variant_name}");
    println!("Selected source: {}", source_seed.to_hex());

    let theme = theme_from_color(source_seed)
        .spec_version(SpecVersion::Spec2025)
        .variant(variant)
        .call();

    // Monta nosso formato simples de paleta.
    let mut content = String::new();

    // Informações da extração.
    content.push_str("version=6\n");

    content.push_str(&format!("source={}\n", source_seed.to_hex()));

    content.push_str(&format!("average_tone={:.1}\n", average_hct.tone()));

    content.push_str(&format!("suggested_mode={}\n", suggested_mode));

    content.push_str(&format!("colorfulness={:.2}\n", colorfulness));

    content.push_str(&format!("variant={}\n", variant_name));

    // Paleta Dark.
    append_scheme(&mut content, "dark", &theme.schemes.dark, variant);

    // Paleta Light.
    append_scheme(&mut content, "light", &theme.schemes.light, variant);

    // Cria o diretório de saída.
    if let Some(parent) = output.parent().filter(|path| !path.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }

    // Grava primeiro em um arquivo temporário.
    // Depois substitui o arquivo de paleta.
    let temporary = output.with_extension("palette.tmp");

    fs::write(&temporary, content)?;
    fs::rename(&temporary, &output)?;

    println!("Paletas Dark e Light geradas em: {}", output.display());

    Ok(())
}

fn append_scheme(output: &mut String, name: &str, scheme: &MaterializedScheme, variant: Variant) {
    let colors = [
        ("background", scheme.background),
        ("surface", scheme.surface),
        ("surface_container", scheme.surface_container),
        ("surface_container_high", scheme.surface_container_high),
        (
            "surface_container_highest",
            scheme.surface_container_highest,
        ),
        ("surface_container_low", scheme.surface_container_low),
        ("surface_container_lowest", scheme.surface_container_lowest),
        ("primary", scheme.primary),
        ("on_primary", scheme.on_primary),
        ("primary_container", scheme.primary_container),
        ("on_primary_container", scheme.on_primary_container),
        ("secondary", scheme.secondary),
        ("secondary_container", scheme.secondary_container),
        ("on_secondary_container", scheme.on_secondary_container),
        ("tertiary", scheme.tertiary),
        ("on_surface", scheme.on_surface),
        ("on_surface_variant", scheme.on_surface_variant),
        ("outline", scheme.outline),
        ("outline_variant", scheme.outline_variant),
        ("error", scheme.error),
    ];

    for (role, color) in colors {
        let color = if variant == Variant::Neutral {
            let hct = Hct::from_argb(color);
            Hct::new(hct.hue(), (hct.chroma() - 15.0).max(0.0), hct.tone()).to_argb()
        } else {
            color
        };
        output.push_str(&format!("{name}.{role}={}\n", color.to_hex()));
    }
    for (index, color) in terminal::palette(scheme).into_iter().enumerate() {
        output.push_str(&format!("{name}.term{index}={}\n", color.to_hex()));
    }
}

fn calc_colourfulness(rgb: &RgbImage) -> f64 {
    let mut rg_diffs = Vec::new();
    let mut yb_diffs = Vec::new();

    for pixel in rgb.pixels() {
        let r = pixel[0] as f64;
        let g = pixel[1] as f64;
        let b = pixel[2] as f64;

        let rg = (r - g).abs();
        let yb = (0.5 * (r + g) - b).abs();

        rg_diffs.push(rg);
        yb_diffs.push(yb);
    }

    let mean_rg = mean(&rg_diffs);
    let mean_yb = mean(&yb_diffs);

    let std_rg = stddev(&rg_diffs, mean_rg);
    let std_yb = stddev(&yb_diffs, mean_yb);

    (std_rg.powi(2) + std_yb.powi(2)).sqrt() + 0.3 * (mean_rg.powi(2) + mean_yb.powi(2)).sqrt()
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }

    values.iter().sum::<f64>() / values.len() as f64
}

fn stddev(values: &[f64], average: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }

    let variance = values
        .iter()
        .map(|value| (value - average).powi(2))
        .sum::<f64>()
        / values.len() as f64;

    variance.sqrt()
}
