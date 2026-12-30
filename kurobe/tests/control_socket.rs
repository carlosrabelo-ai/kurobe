use kurobe::runtime::channels::latest_channel;

#[test]
fn latest_channel_keeps_newest_and_reports_replacement() {
    let (sender, receiver) = latest_channel::<u32>();
    assert!(!sender.send(1));
    assert!(sender.send(2));
    assert_eq!(receiver.take(), Some(2));
    assert_eq!(receiver.take(), None);
    assert!(receiver.wake().try_recv().is_ok());
    assert!(receiver.wake().try_recv().is_err());
}
