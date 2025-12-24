use inquire::{Confirm, Select, Text};
use serde::Deserialize;
use std::process::{Command, Stdio};
use std::path::Path;
use std::io::Write;
use std::thread;
use std::time::Duration;
use indicatif::{ProgressBar, ProgressStyle};
use walkdir::WalkDir;

#[derive(Deserialize, Debug)]
struct BlockDevice {
    name: String,
    size: String,
    model: Option<String>,
    tran: Option<String>,
}

#[derive(Deserialize, Debug)]
struct LsblkOutput {
    blockdevices: Vec<BlockDevice>,
}

fn copy_with_progress(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut total_size = 0;
    for entry in WalkDir::new(src) {
        let entry = entry?;
        if entry.metadata()?.is_file() {
            total_size += entry.metadata()?.len();
        }
    }

    let pb = ProgressBar::new(total_size);
    pb.set_style(ProgressStyle::default_bar()
        .template("{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {bytes}/{total_bytes} ({eta})")
        .unwrap()
        .progress_chars("#>-"));

    for entry in WalkDir::new(src) {
        let entry = entry?;
        let path = entry.path();
        let relative_path = path.strip_prefix(src).unwrap();
        let target_path = dst.join(relative_path);

        if path.is_dir() {
            std::fs::create_dir_all(&target_path)?;
        } else {
            std::fs::copy(path, &target_path)?;
            pb.inc(entry.metadata()?.len());
        }
    }
    pb.finish_with_message("Done");
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let demo_mode = args.contains(&"--demo".to_string());

    if demo_mode {
        println!("🚧 DEMO MODE ACTIVE 🚧");
    }

    // 1. Root Check
    if !demo_mode && unsafe { libc::geteuid() } != 0 {
        eprintln!("❌ Error: Please run with sudo.");
        std::process::exit(1);
    }

    println!("🐧 Custom Linux Bootable USB Tool (Rust)\n");

    // 2. Get ISO Path
    let iso_path = Text::new("Path to ISO file:")
        .with_validator(move |input: &str| {
            if demo_mode || Path::new(input.trim()).exists() {
                Ok(inquire::validator::Validation::Valid)
            } else {
                Ok(inquire::validator::Validation::Invalid("File does not exist".into()))
            }
        })
        .prompt()
        .unwrap();

    // 3. Get Drives (lsblk)
    let parsed: LsblkOutput = if demo_mode {
        LsblkOutput {
            blockdevices: vec![
                BlockDevice {
                    name: "sdb".to_string(),
                    size: "16G".to_string(),
                    model: Some("SanDisk Ultra".to_string()),
                    tran: Some("usb".to_string()),
                },
                BlockDevice {
                    name: "sdc".to_string(),
                    size: "32G".to_string(),
                    model: Some("Kingston DataTraveler".to_string()),
                    tran: Some("usb".to_string()),
                },
            ],
        }
    } else {
        let output = Command::new("lsblk")
            .args(&["-d", "-o", "NAME,SIZE,MODEL,TRAN", "-J"])
            .output()
            .expect("Failed to run lsblk");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    
    // Filter for USB only
    let usb_drives: Vec<&BlockDevice> = parsed.blockdevices
        .iter()
        .filter(|d| d.tran.as_deref() == Some("usb"))
        .collect();

    if usb_drives.is_empty() {
        eprintln!("❌ No USB drives found.");
        return;
    }

    // Map to selection strings
    let options: Vec<String> = usb_drives.iter().map(|d| {
        format!("/dev/{} - {} ({})", d.name, d.model.clone().unwrap_or_default(), d.size)
    }).collect();

    let selection = Select::new("Select USB Drive:", options).prompt().unwrap();
    
    // Extract actual device path (e.g., /dev/sdb)
    let device_name = selection.split_whitespace().next().unwrap(); 

    // Select Write Mode
    let mode_options = vec![
        "Raw Image Write (DD) - Recommended. Copies ISO structure exactly (usually ISO 9660).",
        "Format & Copy (FAT32) - UEFI only. Keeps drive writable, good for adding other files.",
    ];
    let mode_selection = Select::new("Select Write Mode:", mode_options).prompt().unwrap();
    let use_dd = mode_selection.starts_with("Raw");

    // 4. Confirmation
    let confirm = Confirm::new(&format!("WARNING: Wipe {}? This is irreversible.", device_name))
        .with_default(false)
        .prompt()
        .unwrap();

    if !confirm {
        println!("Cancelled.");
        return;
    }

    // 5. Execution
    if demo_mode {
        println!("(Demo) Unmounting {}*", device_name);
        thread::sleep(Duration::from_millis(500));
    } else {
        println!("Unmounting partitions...");
        // Get all partition names (e.g. sda1, sda2) associated with the device
        let output = Command::new("lsblk")
            .arg(device_name)
            .args(&["-n", "-r", "-o", "NAME"])
            .output()
            .expect("Failed to list partitions");
            
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            let part_name = line.trim();
            if !part_name.is_empty() {
                let part_path = format!("/dev/{}", part_name);
                // Try unmount and swapoff
                let _ = Command::new("umount").arg(&part_path).output();
                let _ = Command::new("swapoff").arg(&part_path).output();
            }
        }
    }

    if use_dd {
        println!("🚀 Flashing with DD... (Please wait)");

        if demo_mode {
            println!("(Demo) Flashing {} to {}...", iso_path.trim(), device_name);
            for i in 0..=10 {
                print!("\r(Demo) Progress: {}0%", i);
                std::io::stdout().flush().unwrap();
                thread::sleep(Duration::from_millis(200));
            }
            println!();
            println!("\n✅ Success! Bootable drive created.");
        } else {
            let mut child = Command::new("dd")
                .arg(format!("if={}", iso_path.trim()))
                .arg(format!("of={}", device_name))
                .args(&["bs=4M", "status=progress", "oflag=direct", "conv=fsync"])
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit()) // dd progress goes to stderr
                .spawn()
                .expect("Failed to start dd");

            let status = child.wait().expect("Failed to wait on dd");

            if status.success() {
                println!("\n✅ Success! Bootable drive created.");
            } else {
                eprintln!("\n❌ process failed.");
            }
        }
    } else {
        // Format & Copy Mode
        println!("🚀 Formatting and Copying... (Please wait)");
        
        if demo_mode {
            println!("(Demo) Creating GPT partition table on {}...", device_name);
            thread::sleep(Duration::from_millis(500));
            println!("(Demo) Formatting partition as FAT32...");
            thread::sleep(Duration::from_millis(500));
            println!("(Demo) Mounting ISO and copying files...");
            for i in 0..=10 {
                print!("\r(Demo) Copying: {}0%", i);
                std::io::stdout().flush().unwrap();
                thread::sleep(Duration::from_millis(200));
            }
            println!();
            println!("\n✅ Success! Bootable drive created (UEFI).");
        } else {
            // 1. Create Partition Table & Partition
            // wipefs -a
            let _ = Command::new("wipefs").args(&["-a", device_name]).output();
            
            // parted mklabel gpt
            let status = Command::new("parted")
                .args(&["-s", device_name, "mklabel", "gpt"])
                .status()
                .expect("Failed to run parted mklabel");
            if !status.success() { eprintln!("❌ Failed to create partition table"); return; }

            // parted mkpart primary fat32 1MiB 100%
            let status = Command::new("parted")
                .args(&["-s", device_name, "mkpart", "primary", "fat32", "1MiB", "100%"])
                .status()
                .expect("Failed to run parted mkpart");
            if !status.success() { eprintln!("❌ Failed to create partition"); return; }

            // Determine partition name (e.g. /dev/sdb1 or /dev/nvme0n1p1)
            let part_name = if device_name.chars().last().unwrap().is_numeric() {
                format!("{}p1", device_name)
            } else {
                format!("{}1", device_name)
            };

            // Wait for kernel to update partition table
            thread::sleep(Duration::from_secs(2));

            // mkfs.vfat
            let status = Command::new("mkfs.vfat")
                .args(&["-F32", "-n", "BOOTABLE", &part_name])
                .status()
                .expect("Failed to run mkfs.vfat");
            if !status.success() { eprintln!("❌ Failed to format partition"); return; }

            // Mount ISO and USB
            let iso_mount = "/tmp/rust_flasher_iso";
            let usb_mount = "/tmp/rust_flasher_usb";
            let _ = std::fs::create_dir_all(iso_mount);
            let _ = std::fs::create_dir_all(usb_mount);

            // Ensure clean state
            let _ = Command::new("umount").arg(iso_mount).output();
            let _ = Command::new("umount").arg(usb_mount).output();

            let status = Command::new("mount").args(&["-o", "loop", iso_path.trim(), iso_mount]).status().expect("Failed to mount ISO");
            if !status.success() { eprintln!("❌ Failed to mount ISO"); return; }

            let status = Command::new("mount").args(&[part_name.as_str(), usb_mount]).status().expect("Failed to mount USB");
            if !status.success() { eprintln!("❌ Failed to mount USB partition"); return; }

            println!("📂 Copying files... (This may take a while)");
            
            // Copy files with progress
            match copy_with_progress(Path::new(iso_mount), Path::new(usb_mount)) {
                Ok(_) => {
                    println!("\n✅ Success! Bootable drive created (UEFI).");
                },
                Err(e) => {
                    eprintln!("\n❌ Copy failed: {}", e);
                }
            }

            // Cleanup
            let _ = Command::new("umount").arg(usb_mount).output();
            let _ = Command::new("umount").arg(iso_mount).output();
            let _ = std::fs::remove_dir(usb_mount);
            let _ = std::fs::remove_dir(iso_mount);
        }
    }
}
