use inquire::{Confirm, Select, Text};
use serde::Deserialize;
use std::process::{Command, Stdio};
use std::path::Path;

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

fn main() {
    // 1. Root Check
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("❌ Error: Please run with sudo.");
        std::process::exit(1);
    }

    println!("🐧 Custom Linux Bootable USB Tool (Rust)\n");

    // 2. Get ISO Path
    let iso_path = Text::new("Path to ISO file:")
        .with_validator(|input: &str| {
            if Path::new(input.trim()).exists() {
                Ok(inquire::validator::Validation::Valid)
            } else {
                Ok(inquire::validator::Validation::Invalid("File does not exist".into()))
            }
        })
        .prompt()
        .unwrap();

    // 3. Get Drives (lsblk)
    let output = Command::new("lsblk")
        .args(&["-d", "-o", "NAME,SIZE,MODEL,TRAN", "-J"])
        .output()
        .expect("Failed to run lsblk");
    
    let parsed: LsblkOutput = serde_json::from_slice(&output.stdout).unwrap();
    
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
    let _ = Command::new("umount").arg(format!("{}*", device_name)).output();

    println!("🚀 Flashing... (Please wait)");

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
