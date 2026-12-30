# Installing Sandcore next to Windows

> **What is tested:** installing, starting both systems from the menu, and Secure Boot, on virtual PCs
> with a stand-in for Windows. Nobody has tried it on a real PC or next to a real Windows yet, so
> step 1 (backup) and step 4 (trying it first) are not optional.

For a PC with UEFI and Windows 11. German menu texts are in brackets. Plan about an hour.

## 1. Protect your files

Changing partitions can go wrong, even when every step is right.

1. Copy everything you cannot lose to another drive or a cloud. Not to the USB stick from step 3:
   that one gets erased.
2. Find out whether Windows encrypts the drive (BitLocker). Right-click Start, choose
   *Terminal (Admin)* and run:

   ```powershell
   manage-bde -status C:
   ```

   If it says "Protection On" or "Der Schutz ist aktiviert", open https://aka.ms/myrecoverykey and
   write the recovery key down **on paper**. Windows may ask for it once after the installation.

## 2. Make free space

1. Right-click Start, *Disk Management* (Datenträgerverwaltung).
2. Right-click **C:**, *Shrink Volume* (Volume verkleinern).
3. Enter `153600` for 150 GB. The least that works is about 30 GB (`30720`).
4. The new space must say *Unallocated* (Nicht zugeordnet). Leave it like that: create nothing in it.
5. Do not delete or change any other partition.
6. Restart Windows once and check that it still starts.

If Windows offers much less than you asked for, stop here. Do not use other partition tools.

## 3. Make the USB stick

**This erases the whole stick.** 8 GB or more is enough.

1. Sign in to GitHub, open the [tested build](https://github.com/seelenfrieden1/Sandcore/actions/runs/52787134312)
   and download `sandcore-iso` at the bottom (kept until 13 January 2027). Unpack the ZIP file.
2. Get Rufus from https://rufus.ie and start it.
3. Choose the stick, check its size and letter twice, and choose `sandcore-amd64.iso`.
4. Press *Start*. When Rufus asks how to write it, choose **DD image mode** (DD-Image-Modus).

## 4. Try it first

Nothing is written to your drive in this step.

1. Plug in a network cable if you can.
2. Restart. On MSI boards press **F11** repeatedly until the boot menu appears. Choose the USB stick,
   the entry with "UEFI". Leave Secure Boot on.
3. Choose the first entry, the live system.
4. Check that the picture is right on your screen, and that internet and sound work.

If the screen stays black or something is missing, do not install. Switch off, remove the stick, and
Windows starts as before.

## 5. Install

1. Start from the stick again and choose **Install Sandcore next to Windows (uses free space only)**.
   Never the entry "on its own": that one can erase the whole disk.
2. Choose your language, country and keyboard.
3. Enter your name and a password. You need it for every login.
4. At the partitioning, keep the choice that uses the **largest free space** (größten freien Speicherbereich verwenden).
5. Read the summary before you confirm. It must say that only **two** partitions are formatted:
   one **ext4** and one **swap** ("als ext4", "als Swap"). If it names any other, or an NTFS partition, choose *No* and switch off.
6. Wait until it asks you to restart, and remove the stick.

## 6. First start

1. A menu appears for a few seconds. Sandcore starts by itself; for Windows choose
   **Windows Boot Manager** with the arrow keys.
2. Log in. A window opens and leads you through five steps: internet, launcher, Microsoft account,
   Horizon, and Minecraft's files. Keep your phone ready for the sign-in.
3. Closed it too early? Press Windows key + Return and run `sandcore-setup`.

Now start Windows once from the menu, to see that it works.

## If something goes wrong

- **Windows is not in the menu:** press F11 while the PC starts and choose *Windows Boot Manager*.
- **Windows asks for a recovery key:** enter the key from step 1. If it asks every time, start Windows
  with F11 instead of from Sandcore's menu.
- **The PC always starts Windows:** press F11 and choose *debian*. That is Sandcore.
- **The installer stops with an error:** take a photo of the screen, switch off and remove the stick.

## Removing Sandcore

1. Start Windows with F11 and *Windows Boot Manager*.
2. In Disk Management, find the two partitions directly after C: that Sandcore made: one about as large
   as the space you freed, and one of 2 to 4 GB beside it. Delete only those two. Any Linux partition
   that was there before is not Sandcore's.
3. Right-click C:, *Extend Volume* (Volume erweitern).
4. Press Del while the PC starts, and put *Windows Boot Manager* first in the boot order.
